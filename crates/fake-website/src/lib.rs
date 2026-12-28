//! A website at a made-up address that speaks HTTPS on this machine: it
//! keeps what it was asked and answers as its test says.

use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio_rustls::{TlsAcceptor, rustls};

/// What a request is answered.
pub enum Reply {
    /// These bytes: a status line, headers and a body.
    With(Vec<u8>),
    /// The connection ends with no answer.
    Cut,
    /// Nothing, for as long as the test runs.
    Hold,
}

/// 200 with `body`, and `headers`, each with its line end.
pub fn ok(headers: &str, body: &str) -> Reply {
    let length = body.len();
    Reply::With(
        format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n{headers}\r\n{body}").into_bytes(),
    )
}

/// The name of the file with the way to a website.
const WAY: &str = "way-to-the-website";

/// How a client gets to it: where it is, and the certificate it has. As text
/// where that client is in a process of its own.
#[derive(Clone, Debug)]
pub struct Way {
    at: SocketAddr,
    certificate: Vec<u8>,
}

impl Way {
    /// The one that [`Website::program`] left beside `program`.
    pub fn beside(program: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(program.with_file_name(WAY)).ok()?;
        Some(text.parse().unwrap())
    }

    /// A client to build on that gets there, and nowhere else.
    pub fn client(&self) -> reqwest::ClientBuilder {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(self.certificate.clone().into()).unwrap();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let trusts = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        reqwest::Client::builder()
            .use_preconfigured_tls(trusts)
            .no_proxy()
            .resolve(Website::HOST, self.at)
            .resolve(Website::OTHER, self.at)
    }
}

impl fmt::Display for Way {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ", self.at)?;
        self.certificate
            .iter()
            .try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl FromStr for Way {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let said = || format!("no way to a website: {text}");
        let (at, certificate) = text.split_once(' ').ok_or_else(said)?;
        let byte = |at: usize| u8::from_str_radix(certificate.get(at..at + 2)?, 16).ok();
        let bytes = (0..certificate.len()).step_by(2).map(byte);
        Ok(Self {
            at: at.parse().map_err(|_| said())?,
            certificate: bytes.collect::<Option<_>>().ok_or_else(said)?,
        })
    }
}

pub struct Website {
    asked: Arc<Mutex<Vec<String>>>,
    way: Way,
    folder: tempfile::TempDir,
    serving: tokio::task::JoinHandle<()>,
}

impl Website {
    /// The names it has, and no other.
    pub const HOST: &str = "api.example.com";
    pub const OTHER: &str = "www.example.org";

    pub async fn new(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Self {
        let made = rcgen::generate_simple_self_signed([Self::HOST, Self::OTHER].map(str::to_owned))
            .unwrap();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let key = rustls::pki_types::PrivateKeyDer::try_from(made.signing_key.serialize_der());
        let server = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![made.cert.der().clone()], key.unwrap())
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let way = Way {
            at: listener.local_addr().unwrap(),
            certificate: made.cert.der().to_vec(),
        };
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (acceptor, answer) = (TlsAcceptor::from(Arc::new(server)), Arc::new(answer));
        let serving = tokio::spawn({
            let asked = asked.clone();
            async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let (acceptor, answer, asked) =
                        (acceptor.clone(), answer.clone(), asked.clone());
                    tokio::spawn(async move {
                        let Ok(mut stream) = acceptor.accept(stream).await else {
                            return;
                        };
                        while let Some(request) = read(&mut stream).await {
                            asked.lock().unwrap().push(request.clone());
                            match answer(&request) {
                                Reply::With(bytes) => {
                                    if stream.write_all(&bytes).await.is_err() {
                                        return;
                                    }
                                }
                                Reply::Cut => return,
                                Reply::Hold => std::future::pending().await,
                            }
                        }
                    });
                }
            }
        });
        Self {
            asked,
            way,
            folder: tempfile::tempdir().unwrap(),
            serving,
        }
    }

    /// Its host, as an address of it names that.
    pub fn host(&self) -> String {
        format!("{}:{}", Self::HOST, self.way.at.port())
    }

    pub fn url(&self, path: &str) -> String {
        format!("https://{}{path}", self.host())
    }

    pub fn way(&self) -> &Way {
        &self.way
    }

    /// `program` in a folder of its own, where it finds the way here
    /// ([`Way::beside`]).
    pub fn program(&self, program: &Path) -> PathBuf {
        let there = self.folder.path().join(program.file_name().unwrap());
        // What it links to, if it is a link: that may be relative.
        let program = program.canonicalize().unwrap();
        // Two disks share no file.
        if std::fs::hard_link(&program, &there).is_err() {
            std::fs::copy(&program, &there).unwrap();
        }
        std::fs::write(there.with_file_name(WAY), self.way.to_string()).unwrap();
        there
    }

    /// Every request it was sent, whole.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    /// The first line of each: "GET /v1/things".
    pub fn lines(&self) -> Vec<String> {
        let asked = self.asked().into_iter();
        let line = |request: String| request.split(" HTTP/").next().unwrap().to_owned();
        asked.map(line).collect()
    }
}

impl Drop for Website {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

/// One request, or None once the connection ends.
async fn read(stream: &mut (impl tokio::io::AsyncRead + Unpin)) -> Option<String> {
    let mut bytes = Vec::new();
    loop {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let head = head.to_ascii_lowercase();
            let length = head.split_once("content-length: ").map_or(0, |(_, after)| {
                after.lines().next().unwrap().trim().parse().unwrap()
            });
            if body.len() >= length {
                return Some(text);
            }
        }
        if stream.read_buf(&mut bytes).await.ok()? == 0 {
            return None;
        }
    }
}
