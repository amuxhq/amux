//! A website at a made-up address that speaks HTTPS on this machine: it
//! keeps what it was asked and answers as its test says.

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

pub struct Website {
    pub port: u16,
    asked: Arc<Mutex<Vec<String>>>,
    client: crate::approvals::Websites,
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
        let server = rustls::ServerConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![made.cert.der().clone()], key.unwrap())
            .unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(made.cert.der().clone()).unwrap();
        let trusts = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let here = listener.local_addr().unwrap();
        let client = reqwest::Client::builder()
            .use_preconfigured_tls(trusts)
            .no_proxy()
            .resolve(Self::HOST, here)
            .resolve(Self::OTHER, here);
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
            port: here.port(),
            asked,
            client: crate::approvals::Websites(crate::approvals::client(client)),
            serving,
        }
    }

    pub fn url(&self, path: &str) -> String {
        format!("https://{}:{}{path}", Self::HOST, self.port)
    }

    /// What reaches it, and nothing else.
    pub fn client(&self) -> crate::approvals::Websites {
        self.client.clone()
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
