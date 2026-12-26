//! A small HTTP server for a test: what stands in for a provider's API, or
//! listens to the real one.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::future::Future;
use std::sync::Arc;

use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{HeaderMap, Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::net::TcpListener;

pub struct Asked {
    pub method: String,
    /// The parts of the path, each as it was meant.
    pub path: Vec<String>,
    pub query: BTreeMap<String, String>,
    /// Path and query, as they came.
    pub target: String,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Asked {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    /// Null where there is none.
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }
}

pub struct Answered {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Answered {
    pub fn json(status: u16, body: &Value) -> Self {
        Answered {
            status,
            headers: Vec::new(),
            body: body.to_string().into_bytes(),
        }
    }
}

/// `%2F` and its like, as what they stand for.
fn plain(text: &str) -> String {
    let mut bytes = text.bytes();
    let mut plain = Vec::new();
    while let Some(byte) = bytes.next() {
        plain.push(match byte {
            b'%' => {
                let hex = [bytes.next().unwrap(), bytes.next().unwrap()];
                u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap()
            }
            b'+' => b' ',
            byte => byte,
        });
    }
    String::from_utf8(plain).unwrap()
}

/// Has `answer` answer whatever is asked at the address this answers.
pub async fn serve<A, F>(answer: A) -> String
where
    A: Fn(Asked) -> F + Send + Sync + 'static,
    F: Future<Output = Answered> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let answer = Arc::new(answer);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let answer = answer.clone();
            tokio::spawn(async move {
                let service = service_fn(move |request: Request<Incoming>| {
                    let answer = answer.clone();
                    async move {
                        let (parts, body) = request.into_parts();
                        let query = parts.uri.query().unwrap_or_default().split('&');
                        let target = parts.uri.path_and_query().map(ToString::to_string);
                        let asked = Asked {
                            target: target.unwrap_or_default(),
                            method: parts.method.to_string(),
                            path: parts
                                .uri
                                .path()
                                .trim_matches('/')
                                .split('/')
                                .map(plain)
                                .collect(),
                            query: query
                                .filter_map(|part| part.split_once('='))
                                .map(|(name, value)| (plain(name), plain(value)))
                                .collect(),
                            headers: parts.headers,
                            body: body.collect().await.unwrap().to_bytes(),
                        };
                        let answered = answer(asked).await;
                        let mut response = Response::builder().status(answered.status);
                        for (name, value) in answered.headers {
                            response = response.header(name, value);
                        }
                        let body = Full::new(Bytes::from(answered.body));
                        Ok::<_, Infallible>(response.body(body).unwrap())
                    }
                });
                let serving = http1::Builder::new().serve_connection(TokioIo::new(stream), service);
                let _ = serving.await;
            });
        }
    });
    format!("http://{addr}")
}
