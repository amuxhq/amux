//! A computer on this computer for tests of what is downloaded.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

#[derive(Clone)]
pub struct Served {
    /// `127.0.0.1:<port>`.
    pub address: String,
    how: Arc<Mutex<How>>,
}

#[derive(Default)]
pub struct How {
    /// What is at each path.
    pub files: BTreeMap<String, Vec<u8>>,
    /// Asked without a token, it says where one is to be had.
    pub wants_token: bool,
    /// The next answer longer than this ends after as many bytes.
    pub cuts_at: Option<usize>,
    pub takes_ranges: bool,
    /// Every path asked for, and from which byte.
    pub asked: Vec<(String, usize)>,
}

impl Served {
    pub async fn new(how: How) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let served = Served {
            address: listener.local_addr().unwrap().to_string(),
            how: Arc::new(Mutex::new(how)),
        };
        let answers = served.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                answers.answer(stream).await;
            }
        });
        served
    }

    pub fn change<T>(&self, change: impl FnOnce(&mut How) -> T) -> T {
        change(&mut self.how.lock().unwrap())
    }

    /// What was asked for since this was last called.
    pub fn asked(&self) -> Vec<(String, usize)> {
        self.change(|how| std::mem::take(&mut how.asked))
    }

    async fn answer(&self, mut stream: TcpStream) {
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            match stream.read_u8().await {
                Ok(byte) => request.push(byte),
                Err(_) => return,
            }
        }
        let request = String::from_utf8(request).unwrap().to_lowercase();
        let path = request.split(' ').nth(1).unwrap().to_owned();
        let from = request
            .split_once("range: bytes=")
            .and_then(|(_, rest)| rest.split_once('-')?.0.parse().ok());
        let (head, body, sent) = self.change(|how| {
            how.asked.push((path.clone(), from.unwrap_or(0)));
            if how.wants_token && path.starts_with("/v2/") && !request.contains("bearer let-me-in")
            {
                let realm = format!("Bearer realm=\"http://{}/token\"", self.address);
                let head = format!("401 Unauthorized\r\nwww-authenticate: {realm}");
                return (head, Vec::new(), 0);
            }
            let Some(whole) = how.files.get(&path) else {
                return ("404 Not Found".to_owned(), Vec::new(), 0);
            };
            let from = from.filter(|_| how.takes_ranges);
            let body = whole[from.unwrap_or(0).min(whole.len())..].to_vec();
            let status = match from {
                Some(_) if body.is_empty() => "416 Range Not Satisfiable",
                Some(_) => "206 Partial Content",
                None => "200 OK",
            };
            let sent = match how.cuts_at {
                Some(at) if body.len() > at => {
                    how.cuts_at = None;
                    at
                }
                _ => body.len(),
            };
            (status.to_owned(), body, sent)
        });
        let head = format!(
            "HTTP/1.1 {head}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes()).await;
        let _ = stream.write_all(&body[..sent]).await;
        let _ = stream.shutdown().await;
    }
}
