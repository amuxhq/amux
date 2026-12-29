//! The network of a machine on a Mac, from inside: every connection and
//! datagram that would leave the machine is taken here, and the Mac is asked,
//! over the socket between the two, to open it. See the crate's README.

#![cfg(target_os = "linux")] // out of scope elsewhere: machines run Linux

use std::io;
use std::mem::size_of;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use socket2::{Domain, Protocol, SockAddr, SockRef, Socket, Type};
use tokio::io::unix::AsyncFd;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, Interest};
use tokio::net::{TcpListener, TcpStream, UdpSocket, UnixStream};
use tokio::sync::Semaphore;
use vm_devices::network::{Kind, NAMES, OWN, PORT, Reached, Wanted};

/// Where everything is taken. Nobody else listens there: it is below those
/// programs are given.
const TAKES: u16 = 1027;
const SET_UP: &str = include_str!("set-up");
/// The Mac's number between the two.
const MAC: u32 = 2;
/// How many exchanges of datagrams there are at once. One more is dropped,
/// and whoever sent it tries again.
const EXCHANGES: usize = 256;
/// How long an exchange stays with nothing said: an answer to a name is all
/// there is of one, and others say something more often than this.
const NAMES_STAY: Duration = Duration::from_secs(10);
const OTHERS_STAY: Duration = Duration::from_secs(90);
const DATAGRAM: usize = 64 << 10;

/// Has everything come here, says it is ready, and passes it on for as long
/// as the machine runs.
pub async fn serve(ready: impl FnOnce()) -> Result<()> {
    let here = SocketAddr::from((Ipv4Addr::UNSPECIFIED, TAKES));
    let connections = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
    connections.set_reuse_address(true)?;
    connections.set_ip_transparent_v4(true)?;
    connections.set_nonblocking(true)?;
    connections.bind(&here.into())?;
    connections.listen(1024)?;
    let connections = TcpListener::from_std(connections.into())?;

    let datagrams = transparent_datagrams(here)?;
    let on: i32 = 1;
    // SAFETY: it reads one number.
    let set = unsafe {
        libc::setsockopt(
            datagrams.as_raw_fd(),
            libc::SOL_IP,
            libc::IP_RECVORIGDSTADDR,
            (&raw const on).cast(),
            size_of::<i32>() as u32,
        )
    };
    if set == -1 {
        return Err(io::Error::last_os_error()).context("where datagrams are for");
    }
    set_up()?;
    ready();
    // SAFETY: the socket is open and stays as it is for as long as this has it.
    let datagrams = unsafe { AsyncFd::register(datagrams)? };
    tokio::spawn(take_datagrams(datagrams));
    loop {
        match connections.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(async move {
                    if let Err(error) = pass_connection(stream).await {
                        tracing::debug!("a connection: {error:#}");
                    }
                });
            }
            Err(error) => {
                // Too many are open: some will end.
                tracing::warn!("no connection is taken: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

fn set_up() -> Result<()> {
    let ran = Command::new("/bin/sh")
        .args(["-c", SET_UP, "set-up", &TAKES.to_string()])
        .args([OWN.to_string(), NAMES.to_string()])
        .stdin(Stdio::null())
        .output()?;
    if !ran.status.success() {
        bail!("{}", String::from_utf8_lossy(&ran.stderr));
    }
    Ok(())
}

/// A socket that may have an address of somebody else's.
fn transparent_datagrams(at: SocketAddr) -> io::Result<Socket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.set_ip_transparent_v4(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&at.into())?;
    Ok(socket)
}

/// Asks the Mac for something, and answers whether it was reached.
async fn ask(kind: Kind, to: SocketAddrV4) -> Result<(UnixStream, u8)> {
    let socket = Socket::new(Domain::VSOCK, Type::STREAM, None)?;
    socket.set_nonblocking(true)?;
    match socket.connect(&SockAddr::vsock(MAC, PORT)) {
        Err(error) if error.raw_os_error() != Some(libc::EINPROGRESS) => return Err(error.into()),
        _ => {}
    }
    // Reading, writing and ending are the same for every kind of stream.
    let mut stream = UnixStream::from_std(OwnedFd::from(socket).into())?;
    let wanted = Wanted {
        kind,
        address: *to.ip(),
        port: to.port(),
    };
    stream.writable().await?;
    stream.write_all(&wanted.to_bytes()).await?;
    let reached = stream.read_u8().await?;
    Ok((stream, reached))
}

async fn pass_connection(mut inside: TcpStream) -> Result<()> {
    // Taken as it is, it has the address it was for.
    let SocketAddr::V4(to) = inside.local_addr()? else {
        bail!("it isn't for an address of the fourth version");
    };
    inside.set_nodelay(true)?;
    let (mut mac, reached) = match ask(Kind::Connection, to).await {
        Ok(asked) => asked,
        Err(error) => {
            hang_up(&inside);
            return Err(error);
        }
    };
    if reached != Reached::Yes as u8 {
        hang_up(&inside);
        return Ok(());
    }
    let passed = tokio::io::copy_bidirectional_with_sizes(&mut inside, &mut mac, 1 << 16, 1 << 16);
    if let Err(error) = passed.await {
        // Cut off at one end is cut off at the other, not ended.
        hang_up(&inside);
        return Err(error.into());
    }
    Ok(())
}

/// Closed from now on, it says that it was cut off.
fn hang_up(stream: &TcpStream) {
    let _ = SockRef::from(stream).set_linger(Some(Duration::ZERO));
}

/// Takes the first datagram of every exchange. Those after it come to the
/// exchange's own socket.
async fn take_datagrams(from: AsyncFd<Socket>) {
    let places = Arc::new(Semaphore::new(EXCHANGES));
    let mut buffer = vec![0; DATAGRAM];
    loop {
        let taken = from
            .async_io(Interest::READABLE, |socket| receive(socket, &mut buffer))
            .await;
        let (length, sender, to) = match taken {
            Ok(taken) => taken,
            Err(error) => {
                tracing::debug!("a datagram: {error}");
                continue;
            }
        };
        let Ok(place) = places.clone().try_acquire_owned() else {
            continue;
        };
        let first = buffer[..length].to_vec();
        tokio::spawn(async move {
            if let Err(error) = exchange(sender, to, first).await {
                tracing::debug!("datagrams: {error:#}");
            }
            drop(place);
        });
    }
}

/// A datagram, who sent it and whom it was for.
fn receive(socket: &Socket, into: &mut [u8]) -> io::Result<(usize, SocketAddrV4, SocketAddrV4)> {
    #[repr(align(8))]
    struct Beside([u8; 64]);
    let mut beside = Beside([0; 64]);
    // SAFETY: all zeroes is an address, and a message, of nothing.
    let (mut sender, mut message): (libc::sockaddr_in, libc::msghdr) =
        unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
    let mut part = libc::iovec {
        iov_base: into.as_mut_ptr().cast(),
        iov_len: into.len(),
    };
    message.msg_name = (&raw mut sender).cast();
    message.msg_namelen = size_of::<libc::sockaddr_in>() as u32;
    message.msg_iov = &raw mut part;
    message.msg_iovlen = 1;
    message.msg_control = beside.0.as_mut_ptr().cast();
    message.msg_controllen = beside.0.len() as _;
    // SAFETY: everything it names is above, and as long as it says.
    let length = unsafe { libc::recvmsg(socket.as_raw_fd(), &raw mut message, 0) };
    if length == -1 {
        return Err(io::Error::last_os_error());
    }
    let address = |one: libc::sockaddr_in| {
        let ip = Ipv4Addr::from(u32::from_be(one.sin_addr.s_addr));
        SocketAddrV4::new(ip, u16::from_be(one.sin_port))
    };
    // SAFETY: what came beside is gone over as the system laid it out.
    unsafe {
        let mut one = libc::CMSG_FIRSTHDR(&raw const message);
        while !one.is_null() {
            if (*one).cmsg_level == libc::SOL_IP && (*one).cmsg_type == libc::IP_ORIGDSTADDR {
                let to = libc::CMSG_DATA(one).cast::<libc::sockaddr_in>();
                let to = address(to.read_unaligned());
                return Ok((length as usize, address(sender), to));
            }
            one = libc::CMSG_NXTHDR(&raw const message, one);
        }
    }
    Err(io::Error::other("a datagram for nobody"))
}

/// Passes datagrams between `sender` and whom it writes to, in the name of
/// each.
async fn exchange(sender: SocketAddrV4, to: SocketAddrV4, first: Vec<u8>) -> Result<()> {
    let inside = transparent_datagrams(to.into())?;
    inside.connect(&SocketAddr::from(sender).into())?;
    let inside = UdpSocket::from_std(inside.into())?;
    let (mac, reached) = ask(Kind::Datagrams, to).await?;
    if reached != Reached::Yes as u8 {
        return Ok(());
    }
    let (mut from_mac, mut to_mac) = mac.into_split();
    send(&mut to_mac, &first).await?;
    let stays = if to.port() == 53 {
        NAMES_STAY
    } else {
        OTHERS_STAY
    };
    let mut buffer = vec![0; DATAGRAM];
    // Half of one may have come as the other side says something.
    let (come, mut comes) = tokio::sync::mpsc::channel(16);
    let reader = tokio::spawn(async move {
        while let Ok(length) = from_mac.read_u16().await {
            let mut datagram = vec![0; length.into()];
            if from_mac.read_exact(&mut datagram).await.is_err()
                || come.send(datagram).await.is_err()
            {
                break;
            }
        }
    });
    let passed: Result<()> = loop {
        tokio::select! {
            datagram = comes.recv() => {
                let Some(datagram) = datagram else { break Ok(()) };
                // Whoever asked may have stopped listening.
                let _ = inside.send(&datagram).await;
            }
            received = inside.recv(&mut buffer) => {
                // An error is about one sent before.
                if let Ok(length) = received
                    && let Err(error) = send(&mut to_mac, &buffer[..length]).await
                {
                    break Err(error.into());
                }
            }
            () = tokio::time::sleep(stays) => break Ok(()),
        }
    };
    reader.abort();
    passed
}

async fn send(to: &mut (impl tokio::io::AsyncWrite + Unpin), datagram: &[u8]) -> io::Result<()> {
    let length = u16::try_from(datagram.len()).expect("a datagram's length is so written");
    let mut whole = Vec::with_capacity(2 + datagram.len());
    whole.extend_from_slice(&length.to_be_bytes());
    whole.extend_from_slice(datagram);
    to.write_all(&whole).await
}
