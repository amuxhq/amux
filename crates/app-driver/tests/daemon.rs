//! A daemon answered by hand: every call the driver makes arrives here as
//! it was carried, whatever service it is for. It tests how calls travel,
//! so it knows nothing of what any of them means.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::{Arc, mpsc as std_mpsc};
use std::task::{Context, Poll};

use app_core::kit::{Input, Output};
use app_driver::{Driver, Hosted, Wake, Woken};
use bytes::{Buf as _, Bytes};
use client::{Client, Installation, ManualClock, Surface};
use futures_util::future::BoxFuture;
use http_body::Frame;
use http_body_util::{BodyExt as _, StreamBody};
use patience::PATIENCE;
use prost::Message;
use tokio::sync::{mpsc, oneshot};
use tonic::Status;
use tonic::body::Body;
use tonic::codegen::http::{self, HeaderMap, HeaderValue};

/// The one profile the daemon has, and the host its agents live on.
pub const PROFILE: &[u8] = b"profile-a\0\0\0\0\0\0\0";
pub const HOST: &[u8] = b"host-a\0\0\0\0\0\0\0\0\0\0";
pub const START: i64 = 1_700_000_000_000;

/// A call as it reached the daemon, waiting for its answer.
pub struct Arrived {
    pub path: String,
    pub authority: String,
    said: Body,
    unread: Vec<u8>,
    answer: oneshot::Sender<http::Response<Body>>,
}

/// A stream the daemon answers. Dropping it breaks the connection.
pub struct Line {
    said: Body,
    unread: Vec<u8>,
    answers: mpsc::UnboundedSender<Frame<Bytes>>,
}

#[derive(Clone)]
struct Node(std_mpsc::Sender<Arrived>);

impl tower::Service<http::Request<Body>> for Node {
    type Response = http::Response<Body>;
    type Error = Infallible;
    type Future = BoxFuture<'static, Result<Self::Response, Infallible>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: http::Request<Body>) -> Self::Future {
        let (answer, answered) = oneshot::channel();
        let uri = request.uri().clone();
        let arrived = Arrived {
            path: uri.path().to_owned(),
            authority: uri.authority().map(ToString::to_string).unwrap_or_default(),
            said: request.into_body(),
            unread: Vec::new(),
            answer,
        };
        // What the driver asks for itself, to find a profile.
        if arrived.path.ends_with("/ListProfiles") {
            let profile = wire::Profile {
                id: PROFILE.to_vec(),
                ..Default::default()
            };
            arrived.answer(&wire::ListProfilesResponse {
                profiles: vec![profile],
            });
        } else {
            let _ = self.0.send(arrived);
        }
        Box::pin(async {
            Ok(answered
                .await
                .unwrap_or_else(|_| Status::unavailable("the test dropped the call").into_http()))
        })
    }
}

fn framed(message: &impl Message) -> Frame<Bytes> {
    let mut bytes = vec![0];
    bytes.extend(u32::try_from(message.encoded_len()).unwrap().to_be_bytes());
    message.encode(&mut bytes).unwrap();
    Frame::data(bytes.into())
}

/// The next whole message of a request.
async fn heard<M: Message + Default>(said: &mut Body, unread: &mut Vec<u8>) -> M {
    let read = async {
        loop {
            if let Some((head, rest)) = unread.split_at_checked(5) {
                let length = (&head[1..]).get_u32() as usize;
                if rest.len() >= length {
                    let message = M::decode(&rest[..length]).unwrap();
                    unread.drain(..5 + length);
                    return message;
                }
            }
            let frame = said.frame().await.expect("there is more to hear");
            unread.extend(frame.unwrap().into_data().unwrap());
        }
    };
    tokio::time::timeout(PATIENCE, read)
        .await
        .expect("the driver says what it was given")
}

impl Arrived {
    pub async fn heard<M: Message + Default>(&mut self) -> M {
        heard(&mut self.said, &mut self.unread).await
    }

    pub fn answer(self, message: &impl Message) {
        let line = self.open();
        line.say(message);
        line.close();
    }

    pub fn refuse(self, status: Status) {
        let _ = self.answer.send(status.into_http());
    }

    pub fn open(self) -> Line {
        let (answers, body) = mpsc::unbounded_channel();
        let body = futures_util::stream::unfold(body, |mut body| async move {
            Some((Ok::<_, Infallible>(body.recv().await?), body))
        });
        let mut response = http::Response::new(Body::new(StreamBody::new(body)));
        response
            .headers_mut()
            .insert("content-type", HeaderValue::from_static("application/grpc"));
        let _ = self.answer.send(response);
        Line {
            said: self.said,
            unread: self.unread,
            answers,
        }
    }

    /// The driver let the call go before it was answered.
    pub async fn let_go(&mut self) {
        tokio::time::timeout(PATIENCE, self.answer.closed())
            .await
            .expect("the driver lets the call go");
    }
}

impl Line {
    pub async fn heard<M: Message + Default>(&mut self) -> M {
        heard(&mut self.said, &mut self.unread).await
    }

    pub fn say(&self, message: &impl Message) {
        let _ = self.answers.send(framed(message));
    }

    pub fn close(self) {
        self.fail(&Status::new(tonic::Code::Ok, ""));
    }

    pub fn fail(self, status: &Status) {
        let mut trailers = HeaderMap::new();
        status.add_header(&mut trailers).unwrap();
        let _ = self.answers.send(Frame::trailers(trailers));
    }

    /// The driver let the stream go.
    pub async fn let_go(&self) {
        tokio::time::timeout(PATIENCE, self.answers.closed())
            .await
            .expect("the driver lets the stream go");
    }
}

/// A driver, the daemon it talks to, and a clock only the test moves.
pub struct Outside {
    pub driver: Driver<()>,
    pub clock: ManualClock,
    pub runtime: tokio::runtime::Runtime,
    calls: std_mpsc::Receiver<Arrived>,
    came: VecDeque<Input<()>>,
}

impl Outside {
    pub fn new() -> Self {
        Self::with(None)
    }

    /// One whose app hosts its installation, as a phone does.
    pub fn hosting(hosted: Arc<dyn Hosted>) -> Self {
        Self::with(Some(hosted))
    }

    fn with(hosted: Option<Arc<dyn Hosted>>) -> Self {
        let (heard, calls) = std_mpsc::channel();
        let node = Node(heard);
        let profile = node.clone();
        let installation = Installation::in_memory(node, Surface::Terminal, move |_| {
            Ok(Client::in_memory(profile.clone(), Surface::Terminal))
        });
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let clock = ManualClock::new(START);
        let driver = Driver::new(
            installation,
            runtime.handle().clone(),
            Arc::new(clock.clone()),
            Wake::new(),
        );
        Self {
            driver: match hosted {
                Some(hosted) => driver.hosting(hosted),
                None => driver,
            },
            clock,
            runtime,
            calls,
            came: VecDeque::new(),
        }
    }

    pub fn carry(&self, output: Output) {
        assert_eq!(self.driver.carry(output), None);
    }

    /// The next call to reach the daemon.
    pub fn arrived(&self) -> Arrived {
        self.calls
            .recv_timeout(PATIENCE)
            .expect("a call reaches the daemon")
    }

    /// The next thing the driver posts.
    pub fn came(&mut self) -> Input<()> {
        loop {
            if let Some(input) = self.came.pop_front() {
                return input;
            }
            let patience = i32::try_from(PATIENCE.as_millis()).unwrap();
            assert_eq!(self.driver.wake().wait(patience), Woken::Rung);
            self.came.extend(self.driver.poll());
        }
    }
}
