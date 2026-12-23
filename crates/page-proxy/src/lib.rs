//! What the desktop app's web pages send every request through.
//!
//! A browser takes one proxy for all its pages ask for. This is that proxy: a
//! SOCKS5 listener of our own, which sends each connection where its name
//! says. Names of this machine's go to the device the page is of, through the
//! app's proxy, and never fall back to here; others go to the web, as long as
//! they do not come out at this machine. Only here can that be told: a
//! browser goes by a name, and a name anybody can own may stand for any
//! address.

use std::io::{ErrorKind, Read, Result as Io, Write};
use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Duration;

/// A device's SOCKS proxy, on this machine, for every name under `localhost`
/// and `names`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proxy {
    pub port: u16,
    pub names: Vec<String>,
}

/// Where connections may go.
#[derive(Clone, Debug, Default)]
pub struct Rules {
    pub proxy: Option<Proxy>,
    /// This machine may be reached.
    pub this_device: bool,
}

/// Dropped, it ends every connection made through it.
pub struct Front {
    pub port: u16,
    shared: Arc<Shared>,
}

struct Shared {
    rules: Mutex<Rules>,
    /// The browser asked here for the name only a check asks for.
    checked: AtomicBool,
    /// Hosts that were refused because they are this machine.
    called: Mutex<Vec<String>>,
    /// Told, on a thread of ours, that there are some.
    calls: fn(),
    /// The sockets in use, while it is open.
    open: Mutex<Option<Vec<Weak<TcpStream>>>>,
}

impl Shared {
    /// Has a socket end when the front does; an error if it has.
    fn keep(&self, socket: TcpStream) -> Io<Arc<TcpStream>> {
        let mut open = self.open.lock().expect("nobody panics with it");
        let open = open.as_mut().ok_or(ErrorKind::NotConnected)?;
        let socket = Arc::new(socket);
        open.retain(|it| it.strong_count() > 0);
        open.push(Arc::downgrade(&socket));
        Ok(socket)
    }
}

/// Names that begin so are asked for to see that the browser comes here with
/// them: with its arguments undone, it would take them for this machine.
pub const CHECK: &str = "amux-check-";

#[derive(Debug, PartialEq, Eq)]
enum Way {
    /// It is the check, answered here.
    Check,
    /// To the page's device, through the app's proxy at this port.
    Device(u16),
    /// To this machine.
    Here,
    /// To the web.
    Web,
    Refused,
}

fn way(host: &str, rules: &Rules) -> Way {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let under = |name: &str| {
        host.strip_suffix(name)
            .is_some_and(|it| it.is_empty() || it.ends_with('.'))
    };
    if host.starts_with(CHECK) && under("localhost") {
        return Way::Check;
    }
    let literal = host == "localhost" || host.parse().is_ok_and(is_loopback);
    let named = || {
        let names = rules.proxy.iter().flat_map(|proxy| &proxy.names);
        under("localhost")
            || names
                .into_iter()
                .any(|name| under(&name.to_ascii_lowercase()))
    };
    match &rules.proxy {
        _ if literal && rules.this_device => Way::Here,
        Some(proxy) if literal || named() => Way::Device(proxy.port),
        None if named() && rules.this_device => Way::Here,
        None if literal || named() => Way::Refused,
        _ => Way::Web,
    }
}

fn is_loopback(address: IpAddr) -> bool {
    let address = address.to_canonical();
    address.is_loopback() || address.is_unspecified()
}

/// The addresses this machine has now. They come and go with its networks.
pub fn own_addresses() -> Io<Vec<IpAddr>> {
    let all = if_addrs::get_if_addrs()?;
    Ok(all.iter().map(|it| it.ip()).collect())
}

fn is_here(address: IpAddr) -> Io<bool> {
    let address = address.to_canonical();
    Ok(is_loopback(address) || own_addresses()?.contains(&address))
}

impl Front {
    /// `calls` is told, on another thread, when [`Self::called`] has more.
    pub fn new(rules: Rules, calls: fn()) -> Io<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let shared = Arc::new(Shared {
            rules: Mutex::new(rules),
            checked: AtomicBool::default(),
            called: Mutex::default(),
            calls,
            open: Mutex::new(Some(Vec::new())),
        });
        let front = Self {
            port: listener.local_addr()?.port(),
            shared: shared.clone(),
        };
        std::thread::Builder::new()
            .name("pages' proxy".into())
            .spawn(move || {
                for came in listener.incoming() {
                    let Ok(came) = came else { continue };
                    let Ok(came) = shared.keep(came) else { break };
                    let shared = shared.clone();
                    thread(move || {
                        let _ = serve(came, &shared);
                    });
                }
            })?;
        Ok(front)
    }

    pub fn proxy(&self, through: Proxy) {
        self.shared
            .rules
            .lock()
            .expect("nobody panics with it")
            .proxy = Some(through);
    }

    /// Whether the name of a check was asked for since this was last asked.
    pub fn checked(&self) -> bool {
        self.shared.checked.swap(false, Ordering::AcqRel)
    }

    /// Hosts refused since this was last asked.
    pub fn called(&self) -> Vec<String> {
        std::mem::take(&mut *self.shared.called.lock().expect("nobody panics with it"))
    }
}

impl Drop for Front {
    fn drop(&mut self) {
        let open = self
            .shared
            .open
            .lock()
            .expect("nobody panics with it")
            .take();
        for socket in open.iter().flatten().filter_map(Weak::upgrade) {
            end(&socket);
        }
        // So the listener looks.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
    }
}

/// A connection takes two threads, which do nothing but copy.
fn thread(run: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().stack_size(64 * 1024).spawn(run);
}

fn serve(socket: Arc<TcpStream>, shared: &Shared) -> Io<()> {
    let mut from = &*socket;
    from.set_nodelay(true)?;
    // Whoever connects and does not say where to holds a thread.
    from.set_read_timeout(Some(PATIENCE))?;
    let mut head = [0; 2];
    from.read_exact(&mut head)?;
    if head[0] != 5 {
        // Not SOCKS: the browser took a name for this machine.
        return Ok(());
    }
    from.read_exact(&mut vec![0; head[1].into()])?;
    from.write_all(&[5, 0])?;
    let mut asked = [0; 4];
    from.read_exact(&mut asked)?;
    let mut request = asked.to_vec();
    let mut take = |count: usize| -> Io<Vec<u8>> {
        let mut part = vec![0; count];
        from.read_exact(&mut part)?;
        request.extend(&part);
        Ok(part)
    };
    let host = match asked[3] {
        1 => {
            let part: [u8; 4] = take(4)?.try_into().expect("four were read");
            IpAddr::from(part).to_string()
        }
        4 => {
            let part: [u8; 16] = take(16)?.try_into().expect("sixteen were read");
            IpAddr::from(part).to_string()
        }
        _ => {
            let long = take(1)?[0];
            String::from_utf8_lossy(&take(long.into())?).into_owned()
        }
    };
    let port = take(2)?;
    let port = u16::from_be_bytes([port[0], port[1]]);
    from.set_read_timeout(None)?;

    let rules = shared.rules.lock().expect("nobody panics with it").clone();
    let refuse = |mut from: &TcpStream, why: u8| from.write_all(&[5, why, 0, 1, 0, 0, 0, 0, 0, 0]);
    const NOT_ALLOWED: u8 = 2;
    const NOT_REACHED: u8 = 5;
    let to = match way(&host, &rules) {
        Way::Check => {
            shared.checked.store(true, Ordering::Release);
            from.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])?;
            let _ = from.read(&mut [0; 4096])?;
            return from.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n");
        }
        Way::Device(proxy) => {
            let Ok(device) = TcpStream::connect((Ipv4Addr::LOCALHOST, proxy)) else {
                return refuse(from, NOT_REACHED);
            };
            let device = shared.keep(device)?;
            let mut to = &*device;
            to.write_all(&[5, 1, 0])?;
            to.read_exact(&mut [0; 2])?;
            // Its answer goes back as it is.
            to.write_all(&request)?;
            return pump(socket, device);
        }
        Way::Here => Ok(reach_here(port)),
        Way::Web => (host.as_str(), port)
            .to_socket_addrs()
            .map_or(Ok(None), |all| reach(all, rules.this_device)),
        Way::Refused => Err(()),
    };
    match to {
        Ok(Some(to)) => {
            let to = shared.keep(to)?;
            from.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])?;
            pump(socket, to)
        }
        Ok(None) => refuse(from, NOT_REACHED),
        Err(()) => {
            shared
                .called
                .lock()
                .expect("nobody panics with it")
                .push(host);
            (shared.calls)();
            refuse(from, NOT_ALLOWED)
        }
    }
}

/// How long somebody may take to answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// Connects to a server on this machine, by whichever loopback address it is
/// on. Both at once: Windows takes two seconds to say that nobody is at one.
fn reach_here(port: u16) -> Option<TcpStream> {
    let (tell, first) = mpsc::channel();
    for ip in [
        IpAddr::from(Ipv4Addr::LOCALHOST),
        Ipv6Addr::LOCALHOST.into(),
    ] {
        let tell = tell.clone();
        thread(move || {
            if let Ok(stream) = TcpStream::connect((ip, port)) {
                let _ = tell.send(stream);
            }
        });
    }
    drop(tell);
    first.recv().ok()
}

/// Connects to the first of these that answers. An error when they are this
/// machine and it may not be reached.
fn reach(
    all: impl IntoIterator<Item = SocketAddr>,
    here: bool,
) -> std::result::Result<Option<TcpStream>, ()> {
    let mut refused = false;
    for to in all {
        // Not known is not allowed.
        if !here && is_here(to.ip()).unwrap_or(true) {
            refused = true;
        } else if let Ok(stream) = TcpStream::connect_timeout(&to, PATIENCE) {
            return Ok(Some(stream));
        }
    }
    if refused { Err(()) } else { Ok(None) }
}

/// Copies both ways until both are done. The two threads share the sockets:
/// a duplicate of one that has only just connected may not know that it has,
/// and then refuses to pass on that one side is done.
fn pump(from: Arc<TcpStream>, to: Arc<TcpStream>) -> Io<()> {
    to.set_nodelay(true)?;
    let other = (from.clone(), to.clone());
    thread(move || copy(&other.0, &other.1));
    copy(&to, &from);
    Ok(())
}

/// One side may be done and still listen; one that broke does neither.
fn copy(mut from: &TcpStream, mut to: &TcpStream) {
    if std::io::copy(&mut from, &mut to).is_ok() {
        let _ = to.shutdown(Shutdown::Write);
    } else {
        end(from);
        end(to);
    }
}

/// Ends a socket, for a thread that waits on it too.
fn end(socket: &TcpStream) {
    let _ = socket.shutdown(Shutdown::Both);
    // There, who waits already is not told.
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawSocket as _;

        use windows_sys::Win32::System::IO::CancelIoEx;

        // SAFETY: cancels what waits on a socket that is open here.
        unsafe { CancelIoEx(socket.as_raw_socket() as _, std::ptr::null()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(proxy: bool, this_device: bool) -> Rules {
        let names = vec!["shop.test".to_owned()];
        Rules {
            proxy: proxy.then_some(Proxy { port: 7, names }),
            this_device,
        }
    }

    /// Asks a front for a host as a browser does; its answer's second byte.
    fn ask(front: &Front, host: &str, port: u16) -> (u8, TcpStream) {
        let mut to = TcpStream::connect((Ipv4Addr::LOCALHOST, front.port)).unwrap();
        to.write_all(&[5, 1, 0]).unwrap();
        to.read_exact(&mut [0; 2]).unwrap();
        let mut request = vec![5, 1, 0, 3, host.len() as u8];
        request.extend(host.as_bytes());
        request.extend(port.to_be_bytes());
        to.write_all(&request).unwrap();
        let mut answer = [0; 10];
        to.read_exact(&mut answer).unwrap();
        (answer[1], to)
    }

    #[test]
    fn a_name_goes_to_the_device_it_is_of_or_nowhere() {
        let another = rules(true, false);
        for host in [
            "localhost",
            "LOCALHOST.",
            "app.localhost",
            "127.0.0.1",
            "127.9.9.9",
            "::1",
            "::ffff:127.0.0.1",
            "0.0.0.0",
            "shop.test",
            "api.shop.test",
        ] {
            assert_eq!(way(host, &another), Way::Device(7), "{host}");
        }
        assert_eq!(way("example.com", &another), Way::Web);
        assert_eq!(way("notshop.test", &another), Way::Web);
        assert_eq!(way("notlocalhost", &another), Way::Web);
        // A literal address is this machine's own where the page is.
        assert_eq!(way("127.0.0.1", &rules(true, true)), Way::Here);
        assert_eq!(way("app.localhost", &rules(true, true)), Way::Device(7));
        // With no proxy there is nowhere to send them.
        assert_eq!(way("localhost", &rules(false, false)), Way::Refused);
        assert_eq!(way("app.localhost", &rules(false, false)), Way::Refused);
        assert_eq!(way("app.localhost", &rules(false, true)), Way::Here);
    }

    #[test]
    fn a_page_of_another_device_never_reaches_a_server_here() {
        let server = TcpListener::bind(("0.0.0.0", 0)).unwrap();
        server.set_nonblocking(true).unwrap();
        let port = server.local_addr().unwrap().port();
        let own = if_addrs::get_if_addrs().unwrap();
        let own = own.iter().map(|it| it.ip()).filter(IpAddr::is_ipv4);
        let front = Front::new(rules(false, false), || {}).unwrap();
        // The last is a name that comes out here and is not one of ours: what
        // Windows calls this machine, or a number others read as 127.0.0.1.
        let name = std::env::var("COMPUTERNAME").unwrap_or("2130706433".into());
        for host in ["localhost", "127.0.0.1", "::1", "0.0.0.0", &name]
            .map(String::from)
            .into_iter()
            .chain(own.map(|it| it.to_string()))
        {
            assert_ne!(ask(&front, &host, port).0, 0, "{host}");
            assert_eq!(front.called(), [host]);
        }
        // A dead proxy is no reason to look here either.
        front.proxy(Proxy {
            port: 1,
            names: Vec::new(),
        });
        assert_ne!(ask(&front, "app.localhost", port).0, 0);
        // Not so much as a connection was made.
        assert!(server.accept().is_err());
    }

    #[test]
    fn connections_end_with_the_front() {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = server.local_addr().unwrap().port();
        let front = Front::new(rules(false, true), || {}).unwrap();
        // One that never says where to, one in use both ways, and one whose
        // page is done sending and still listens.
        let mut silent = TcpStream::connect((Ipv4Addr::LOCALHOST, front.port)).unwrap();
        silent.write_all(&[5, 1, 0]).unwrap();
        silent.read_exact(&mut [0; 2]).unwrap();
        let (_, mut used) = ask(&front, "localhost", port);
        let (mut used_there, _) = server.accept().unwrap();
        let (_, mut half) = ask(&front, "localhost", port);
        let (mut half_there, _) = server.accept().unwrap();
        half.shutdown(Shutdown::Write).unwrap();
        assert_eq!(half_there.read(&mut [0]).unwrap(), 0);
        let shared = Arc::downgrade(&front.shared);
        drop(front);
        // However it ends, it does.
        for end in [&mut silent, &mut used, &mut half, &mut used_there] {
            assert!(!matches!(end.read(&mut [0]), Ok(1..)));
        }
        // The servers here never hang up, and no thread waits for them to.
        while shared.strong_count() > 0 {
            std::thread::yield_now();
        }
    }

    #[test]
    fn what_is_let_through_goes_both_ways() {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = server.local_addr().unwrap().port();
        let here = std::thread::spawn(move || {
            let (mut came, _) = server.accept().unwrap();
            let mut said = String::new();
            came.read_to_string(&mut said).unwrap();
            came.write_all(said.to_uppercase().as_bytes()).unwrap();
        });
        // One front in the place of the app's proxy, with one before it.
        let device = Front::new(rules(false, true), || {}).unwrap();
        let proxy = Proxy {
            port: device.port,
            names: Vec::new(),
        };
        let rules = Rules {
            proxy: Some(proxy),
            this_device: false,
        };
        let front = Front::new(rules, || {}).unwrap();
        let (answer, mut to) = ask(&front, "app.localhost", port);
        assert_eq!(answer, 0);
        to.write_all(b"hello").unwrap();
        to.shutdown(Shutdown::Write).unwrap();
        let mut said = String::new();
        to.read_to_string(&mut said).unwrap();
        assert_eq!(said, "HELLO");
        here.join().unwrap();
    }
}
