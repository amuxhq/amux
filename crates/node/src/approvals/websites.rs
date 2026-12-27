//! Making one web request with a person's keys in it, and what its agent is
//! told of the answer.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use reqwest::header::{CONTENT_ENCODING, HeaderName, HeaderValue};
use reqwest::{Client, Method, Response};
use secret_core::{Hidden, Key};
use sha2::{Digest, Sha256};
use wire::UseWebsite;

/// What an agent is shown of an answer; all of a longer one is in a file.
const SHOWN: usize = 20 * 1024;
/// The most that is taken of an answer.
const MOST: usize = 20 * 1024 * 1024;

/// Where requests go: the internet, but in a test.
#[derive(Clone, Debug)]
pub struct Websites(pub Client);

impl Default for Websites {
    fn default() -> Self {
        Self(client(tls::https()))
    }
}

/// A client that sends a key where it was allowed and nowhere else.
pub fn client(on: reqwest::ClientBuilder) -> Client {
    on.https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .user_agent("amux")
        .build()
        .expect("an HTTPS client builds")
}

impl Websites {
    /// Makes `asked`, which `secret_core::website` took, with `keys`, and says
    /// what came of it, for its agent. None of the keys is in that, or in the
    /// file in `blobs` that a long answer is put in.
    pub(super) async fn ask(
        &self,
        asked: &UseWebsite,
        keys: &BTreeMap<String, Key>,
        within: Duration,
        blobs: &Path,
    ) -> String {
        let filled = match secret_core::fill(asked, keys) {
            Ok(filled) => filled,
            Err(why) => return format!("It was not sent. {why}"),
        };
        let method = Method::from_bytes(asked.method.as_bytes()).expect("one of six methods");
        let mut request = self.0.request(method, &asked.url).timeout(within);
        for (name, value) in &filled.headers {
            let name = HeaderName::from_bytes(name.as_bytes());
            let value = HeaderValue::from_bytes(value.as_bytes());
            let (Ok(name), Ok(mut value)) = (name, value) else {
                return "It was not sent. A header can't carry what is in it.".into();
            };
            value.set_sensitive(true);
            request = request.header(name, value);
        }
        if !asked.body.is_empty() {
            request = request.body(asked.body.clone());
        }
        let answered = match request.send().await {
            Ok(answered) => answered,
            Err(error) if error.is_connect() || error.is_builder() => {
                let why = hidden(&filled.hidden, &why(error));
                return format!("It was not sent: {why}.");
            }
            Err(error) => {
                let why = hidden(&filled.hidden, &why(error));
                return format!(
                    "The connection was lost before the answer came: {why}. The request may have \
                     gone through."
                );
            }
        };
        told(answered, &filled.hidden, blobs).await
    }
}

/// An error and what caused it, without the address, which the agent has.
fn why(error: reqwest::Error) -> String {
    let error = error.without_url();
    let mut why = error.to_string();
    let mut cause = std::error::Error::source(&error);
    while let Some(error) = cause {
        why.push_str(&format!(": {error}"));
        cause = error.source();
    }
    why
}

fn hidden(hidden: &Hidden, text: &str) -> String {
    String::from_utf8_lossy(&hidden.hide(text.as_bytes(), false)).into_owned()
}

async fn told(mut answered: Response, keys: &Hidden, blobs: &Path) -> String {
    let status = answered.status();
    let mut head = format!("HTTP {status}\n").into_bytes();
    for (name, value) in answered.headers() {
        head.extend_from_slice(name.as_str().as_bytes());
        head.extend_from_slice(b": ");
        head.extend_from_slice(value.as_bytes());
        head.push(b'\n');
    }
    let head = keys.hide(&head, false);
    let head = String::from_utf8_lossy(&head);
    // Not asked for, and a key in it could not be seen.
    let coded = answered.headers().get(CONTENT_ENCODING);
    if coded.is_some_and(|coded| !coded.as_bytes().eq_ignore_ascii_case(b"identity")) {
        return format!("{head}\n[The body came compressed, so amux left it out.]");
    }
    let mut body = Vec::new();
    let mut cut = None;
    loop {
        match answered.chunk().await {
            Ok(Some(chunk)) if body.len() + chunk.len() > MOST => {
                cut = Some("[The rest was left out: amux takes 20 MB at most.]".to_owned());
            }
            Ok(Some(chunk)) => {
                body.extend_from_slice(&chunk);
                continue;
            }
            Ok(None) => {}
            Err(error) => {
                let why = hidden(keys, &why(error));
                cut = Some(format!("[The connection was lost here: {why}.]"));
            }
        }
        break;
    }
    let body = keys.hide(&body, cut.is_some());
    let mut told = format!("{head}\n");
    match std::str::from_utf8(&body) {
        Ok(text) if body.len() <= SHOWN => told.push_str(text),
        text => {
            let kept = in_a_file(&body, blobs).await;
            if let Ok(text) = text {
                told.push_str(&text[..text.floor_char_boundary(SHOWN)]);
                told.push_str("\n\n[The rest was left out here. ");
            } else {
                told.push_str("[It isn't text. ");
            }
            let size = body.len().div_ceil(1024);
            told.push_str(&match kept {
                Ok(path) => format!("All {size} KB of it are in {path}]"),
                Err(error) => format!("Keeping all {size} KB of it in a file failed: {error}]"),
            });
        }
    }
    if let Some(cut) = cut {
        told.push_str("\n\n");
        told.push_str(&cut);
    }
    told
}

/// Keeps `body` with the agent's other files, which it may read and which go
/// when it does.
async fn in_a_file(body: &[u8], blobs: &Path) -> std::io::Result<String> {
    let (body, blobs) = (body.to_vec(), blobs.to_owned());
    let kept = tokio::task::spawn_blocking(move || {
        let hash = Sha256::digest(&body);
        crate::blobs::write_blob(&blobs, &hash, &body)?;
        Ok(blobs.join(crate::blobs::hex(&hash)).display().to_string())
    });
    kept.await.map_err(std::io::Error::other)?
}
