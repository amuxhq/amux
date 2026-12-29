//! The carrier against a fake far host: a probe service on a tonic server
//! of its own, reached over in-memory pipes the test can cut, behind a
//! client entry whose own handlers are a probe too, so every answer says
//! which side gave it.

use std::collections::HashMap;
use std::str::FromStr as _;
use std::sync::Mutex;
use std::time::Duration;

use bytes::{Buf as _, BufMut as _};
use futures_util::StreamExt as _;
use hyper_util::rt::TokioIo;
use link_layer::link::ChannelClass;
use link_layer::link::link_log::CarriedOutcome;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;
use tonic::codec::{Codec, DecodeBuf, Decoder, EncodeBuf, Encoder};
use tonic::codegen::http::uri::PathAndQuery;
use tonic::transport::{Endpoint, Server};

use super::*;
use crate::api::{Entrance, Entry, Surface};

/// A message is its bytes: the probe needs no schema.
#[derive(Clone, Copy, Default)]
struct Raw;

impl Codec for Raw {
    type Encode = Vec<u8>;
    type Decode = Vec<u8>;
    type Encoder = Raw;
    type Decoder = Raw;
    fn encoder(&mut self) -> Raw {
        Raw
    }
    fn decoder(&mut self) -> Raw {
        Raw
    }
}

impl Encoder for Raw {
    type Item = Vec<u8>;
    type Error = Status;
    fn encode(&mut self, item: Vec<u8>, dst: &mut EncodeBuf<'_>) -> Result<(), Status> {
        dst.put_slice(&item);
        Ok(())
    }
}

impl Decoder for Raw {
    type Item = Vec<u8>;
    type Error = Status;
    fn decode(&mut self, src: &mut DecodeBuf<'_>) -> Result<Option<Vec<u8>>, Status> {
        Ok(Some(src.copy_to_bytes(src.remaining()).to_vec()))
    }
}

type Messages = std::pin::Pin<Box<dyn futures_util::Stream<Item = Result<Vec<u8>, Status>> + Send>>;

/// A test-only service: `Who` says who answered, with the authority and
/// caller header it saw; `Ticks` streams until dropped; `Echo` answers
/// each message of a two-way stream as it comes; `Hang` never answers;
/// `Second` answers with what it was sent, but not the first time it is
/// called;
/// `Size` answers how many bytes its message held.
#[derive(Clone)]
struct Probe {
    name: &'static str,
    /// What the probe saw happen, for a test to wait on.
    events: mpsc::UnboundedSender<&'static str>,
    /// Whether `Second` was called.
    called: Arc<std::sync::atomic::AtomicBool>,
}

impl tonic::server::NamedService for Probe {
    const NAME: &'static str = "probe.Probe";
}

impl Service<http::Request<Body>> for Probe {
    type Response = http::Response<Body>;
    type Error = Infallible;
    type Future = BoxFuture<'static, Result<http::Response<Body>, Infallible>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: http::Request<Body>) -> Self::Future {
        let seen = format!(
            "answered-by={} authority={} caller={}",
            self.name,
            request
                .uri()
                .authority()
                .map_or("-", |authority| authority.as_str()),
            request
                .headers()
                .get(wire::CALLER_HEADER)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("-"),
        );
        let (events, called) = (self.events.clone(), self.called.clone());
        let path = request.uri().path().to_owned();
        Box::pin(async move {
            let mut grpc = tonic::server::Grpc::new(Raw);
            Ok(match path.as_str() {
                "/probe.Probe/Who" => {
                    let who = tower::service_fn(move |_: tonic::Request<Vec<u8>>| {
                        let seen = seen.clone();
                        async move { Ok::<_, Status>(tonic::Response::new(seen.into_bytes())) }
                    });
                    grpc.unary(who, request).await
                }
                "/probe.Probe/Size" => {
                    let size = tower::service_fn(|request: tonic::Request<Vec<u8>>| async move {
                        let size = request.into_inner().len() as u64;
                        Ok::<_, Status>(tonic::Response::new(size.to_be_bytes().to_vec()))
                    });
                    grpc.max_decoding_message_size(usize::MAX)
                        .unary(size, request)
                        .await
                }
                "/probe.Probe/Hang" => {
                    let hang = tower::service_fn(|_: tonic::Request<Vec<u8>>| {
                        std::future::pending::<Result<tonic::Response<Vec<u8>>, Status>>()
                    });
                    grpc.unary(hang, request).await
                }
                "/probe.Probe/Second" => {
                    let second = tower::service_fn(move |request: tonic::Request<Vec<u8>>| {
                        let _ = events.send("second called");
                        let answers = called.swap(true, std::sync::atomic::Ordering::SeqCst);
                        async move {
                            if !answers {
                                std::future::pending::<()>().await;
                            }
                            Ok::<_, Status>(tonic::Response::new(request.into_inner()))
                        }
                    });
                    grpc.unary(second, request).await
                }
                "/probe.Probe/Ticks" => {
                    let ticks = tower::service_fn(move |_: tonic::Request<Vec<u8>>| {
                        let gone = Gone(events.clone());
                        async move {
                            let ticks =
                                futures_util::stream::unfold((0u8, gone), |(n, gone)| async move {
                                    tokio::time::sleep(Duration::from_millis(10)).await;
                                    Some((Ok(vec![n]), (n.wrapping_add(1), gone)))
                                });
                            Ok::<_, Status>(tonic::Response::new(Box::pin(ticks) as Messages))
                        }
                    });
                    grpc.server_streaming(ticks, request).await
                }
                "/probe.Probe/Count" => {
                    let count = tower::service_fn(
                        |request: tonic::Request<tonic::Streaming<Vec<u8>>>| async move {
                            let parts: Vec<_> = request.into_inner().collect().await;
                            Ok::<_, Status>(tonic::Response::new(vec![parts.len() as u8]))
                        },
                    );
                    grpc.client_streaming(count, request).await
                }
                "/probe.Probe/Echo" => {
                    let echo = tower::service_fn(
                        |request: tonic::Request<tonic::Streaming<Vec<u8>>>| async move {
                            let echoed = request.into_inner().map(|message| {
                                message.map(|message| [b"echo ".as_slice(), &message].concat())
                            });
                            Ok::<_, Status>(tonic::Response::new(Box::pin(echoed) as Messages))
                        },
                    );
                    grpc.streaming(echo, request).await
                }
                _ => Status::unimplemented("").into_http(),
            })
        })
    }
}

/// Says the ticks stream was dropped, when the probe drops it.
struct Gone(mpsc::UnboundedSender<&'static str>);

impl Drop for Gone {
    fn drop(&mut self) {
        let _ = self.0.send("ticks dropped");
    }
}

/// The far host: a probe served on a tonic server of its own, as a link's
/// streams are served, with no router in front.
struct Far {
    id: HostId,
    connections: mpsc::Sender<tokio::io::DuplexStream>,
    /// The pumps between each connection's two pipes: aborting them is
    /// the link failing.
    pumps: Arc<Mutex<Vec<AbortHandle>>>,
    /// How long the link takes to carry each [`SLOW_LINK_PART`] towards
    /// the far host, if it is slow.
    slow: Option<Duration>,
    events: mpsc::UnboundedReceiver<&'static str>,
}

/// How much a slow link carries towards the far host at a time.
const SLOW_LINK_PART: usize = 16 * 1024;

impl Far {
    /// A far host whose link carries [`SLOW_LINK_PART`] towards it every
    /// `each`, and answers back at once.
    fn slow(each: Duration) -> Self {
        Self {
            slow: Some(each),
            ..Self::new()
        }
    }

    fn new() -> Self {
        let (events_tx, events) = mpsc::unbounded_channel();
        let (connections, accepted) = mpsc::channel(8);
        let incoming = futures_util::stream::unfold(accepted, |mut accepted| async move {
            accepted
                .recv()
                .await
                .map(|io| (Ok::<_, std::io::Error>(io), accepted))
        });
        tokio::spawn(
            Server::builder()
                .add_service(Probe {
                    name: "far",
                    events: events_tx,
                    called: Arc::default(),
                })
                .serve_with_incoming(incoming),
        );
        Self {
            // Each far host its own id, so a test reading the process's log
            // finds only its own calls.
            id: HostId::from_u128(
                0x0192_f0c8_7a51_7c3e_9d2f_3b1c_5e6a_0000
                    + u128::from(NEXT_FAR.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
            ),
            connections,
            pumps: Arc::default(),
            slow: None,
            events,
        }
    }

    /// A channel to the far host, built for its id as a link's is.
    fn channel(&self) -> Channel {
        let (connections, pumps, slow) = (self.connections.clone(), self.pumps.clone(), self.slow);
        Endpoint::from_shared(format!("https://{}", wire::authority(&self.id)))
            .unwrap()
            .connect_with_connector_lazy(tower::service_fn(move |_: http::Uri| {
                let (connections, pumps) = (connections.clone(), pumps.clone());
                async move {
                    let (here, near) = tokio::io::duplex(1 << 16);
                    let (mut far, there) = tokio::io::duplex(1 << 16);
                    connections
                        .send(there)
                        .await
                        .map_err(|_| std::io::Error::other("the far host is gone"))?;
                    let pump = match slow {
                        None => tokio::spawn(async move {
                            let mut near = near;
                            let _ = tokio::io::copy_bidirectional(&mut near, &mut far).await;
                        }),
                        Some(each) => {
                            let (mut near_out, mut near_in) = tokio::io::split(near);
                            let (mut far_out, mut far_in) = tokio::io::split(far);
                            let back = tokio::spawn(async move {
                                let _ = tokio::io::copy(&mut far_out, &mut near_in).await;
                            });
                            pumps.lock().unwrap().push(back.abort_handle());
                            tokio::spawn(async move {
                                use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
                                let mut part = vec![0; SLOW_LINK_PART];
                                while let Ok(read @ 1..) = near_out.read(&mut part).await {
                                    tokio::time::sleep(each).await;
                                    if far_in.write_all(&part[..read]).await.is_err() {
                                        break;
                                    }
                                }
                            })
                        }
                    };
                    pumps.lock().unwrap().push(pump.abort_handle());
                    Ok::<_, std::io::Error>(TokioIo::new(here))
                }
            }))
    }

    /// The link under every connection fails.
    fn sever(&self) {
        for pump in self.pumps.lock().unwrap().drain(..) {
            pump.abort();
        }
    }

    async fn saw(&mut self, event: &str) {
        let seen = tokio::time::timeout(Duration::from_secs(10), self.events.recv())
            .await
            .expect("the far host saw it in time");
        assert_eq!(seen, Some(event));
    }
}

/// The hosts a carrier reaches, and how.
#[derive(Default)]
struct Hosts(HashMap<HostId, Result<Channel, Unreached>>);

impl Reach for Hosts {
    fn channel(&self, host: HostId, _: ChannelClass) -> BoxFuture<'_, Result<Channel, Unreached>> {
        let reached = self
            .0
            .get(&host)
            .cloned()
            .unwrap_or(Err(Unreached::Unreachable));
        Box::pin(async move { reached })
    }

    fn name(&self, _: HostId) -> String {
        "desk".to_owned()
    }
}

/// Hosts that go by doing what they are asked, before they have answered.
struct Going(Hosts);

impl Reach for Going {
    fn channel(
        &self,
        host: HostId,
        class: ChannelClass,
    ) -> BoxFuture<'_, Result<Channel, Unreached>> {
        self.0.channel(host, class)
    }

    fn name(&self, host: HostId) -> String {
        self.0.name(host)
    }

    fn went(
        &self,
        _: HostId,
        request: http::Request<Body>,
    ) -> BoxFuture<'_, Option<http::Response<Body>>> {
        let done = tower::service_fn(|request: tonic::Request<Vec<u8>>| async move {
            Ok::<_, Status>(tonic::Response::new(request.into_inner()))
        });
        Box::pin(async move { Some(tonic::server::Grpc::new(Raw).unary(done, request).await) })
    }
}

/// A host that is never reached within any test's time.
struct Stuck;

impl Reach for Stuck {
    fn channel(&self, _: HostId, _: ChannelClass) -> BoxFuture<'_, Result<Channel, Unreached>> {
        Box::pin(std::future::pending())
    }

    fn name(&self, _: HostId) -> String {
        "desk".to_owned()
    }
}

/// The next far host's number.
static NEXT_FAR: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(1);

const OWN: HostId = HostId::from_u128(0x0192_f0c8_7a51_7c3e_9d2f_aaaa_aaaa_aaaa);

/// The phone's entry, with a probe for its own handlers and a carrier
/// reaching `reach`.
fn near(reach: impl Reach) -> Entrance {
    let (events, _) = mpsc::unbounded_channel();
    let handlers = tonic::service::Routes::new(Probe {
        name: "near",
        events,
        called: Arc::default(),
    });
    crate::api::client_entrance(
        &Weak::new(),
        Entry::Phone,
        OWN,
        handlers,
        Carrier::new(OWN, Arc::new(reach)),
    )
}

fn reaching(far: &Far) -> Hosts {
    Hosts(HashMap::from([(far.id, Ok(far.channel()))]))
}

/// A client of `entrance` addressing `authority`, as the phone's stubs
/// call it in memory: no authority is a call to its own node.
async fn client(entrance: &Entrance, authority: Option<String>) -> tonic::client::Grpc<Entrance> {
    let entrance = entrance.clone();
    let mut grpc = match authority {
        Some(authority) => tonic::client::Grpc::with_origin(
            entrance,
            format!("http://{authority}").parse().unwrap(),
        ),
        None => tonic::client::Grpc::new(entrance),
    };
    grpc.ready().await.unwrap();
    grpc
}

async fn who(entrance: &Entrance, authority: Option<String>) -> Result<String, Status> {
    let mut grpc = client(entrance, authority).await;
    let mut request = tonic::Request::new(Vec::new());
    // The iPhone app names itself, as every client does.
    request
        .metadata_mut()
        .insert(wire::SURFACE_HEADER, "ios".parse().unwrap());
    // A client claiming to be someone: the entry's word replaces it.
    request.metadata_mut().insert_bin(
        wire::CALLER_HEADER,
        tonic::metadata::MetadataValue::from_bytes(b"an agent, honestly"),
    );
    grpc.unary(request, PathAndQuery::from_static("/probe.Probe/Who"), Raw)
        .await
        .map(|answer| String::from_utf8(answer.into_inner()).unwrap())
}

#[tokio::test]
async fn a_call_for_another_host_is_carried_there_as_the_entrys_caller() {
    let far = Far::new();
    let entrance = near(reaching(&far));
    let desk = wire::authority(&far.id);
    let person = Caller::person_here(Surface::Ios).header(OWN).unwrap();
    assert_eq!(
        who(&entrance, Some(desk.clone())).await.unwrap(),
        format!("answered-by=far authority={desk} caller={person}")
    );
    for here in [
        None,
        Some("amux.local".to_owned()),
        Some(wire::authority(&OWN)),
        Some(desk.to_uppercase()),
    ] {
        let answer = who(&entrance, here.clone()).await.unwrap();
        assert!(
            answer.starts_with("answered-by=near ") && answer.ends_with(" caller=-"),
            "{here:?}: {answer}"
        );
    }
}

#[tokio::test]
async fn a_carried_stream_runs_until_the_caller_drops_it_which_cancels_it_at_the_owner() {
    let mut far = Far::new();
    let entrance = near(reaching(&far));
    let mut ticks = client(&entrance, Some(wire::authority(&far.id)))
        .await
        .server_streaming(
            tonic::Request::new(Vec::new()),
            PathAndQuery::from_static("/probe.Probe/Ticks"),
            Raw,
        )
        .await
        .unwrap()
        .into_inner();
    assert_eq!(ticks.next().await.unwrap().unwrap(), vec![0]);
    assert_eq!(ticks.next().await.unwrap().unwrap(), vec![1]);
    drop(ticks);
    far.saw("ticks dropped").await;
}

#[tokio::test]
async fn a_two_way_stream_is_carried_message_by_message() {
    let far = Far::new();
    let entrance = near(reaching(&far));
    let (up, outbound) = mpsc::channel::<Vec<u8>>(1);
    let outbound = tokio_stream_of(outbound);
    let mut down = client(&entrance, Some(wire::authority(&far.id)))
        .await
        .streaming(
            tonic::Request::new(outbound),
            PathAndQuery::from_static("/probe.Probe/Echo"),
            Raw,
        )
        .await
        .unwrap()
        .into_inner();
    for word in ["one", "two", "three"] {
        up.send(word.as_bytes().to_vec()).await.unwrap();
        // Each answer arrives before the next message is sent.
        let back = down.next().await.unwrap().unwrap();
        assert_eq!(back, format!("echo {word}").into_bytes());
    }
    drop(up);
    assert!(down.next().await.is_none(), "a half-close ends the stream");
}

fn tokio_stream_of(
    mut receiver: mpsc::Receiver<Vec<u8>>,
) -> impl futures_util::Stream<Item = Vec<u8>> + Send + 'static {
    futures_util::stream::poll_fn(move |cx| receiver.poll_recv(cx))
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_does_not_begin_within_its_limit_is_aborted() {
    let far = Far::new();
    let entrance = near(reaching(&far));
    let started = tokio::time::Instant::now();
    let answer = client(&entrance, Some(wire::authority(&far.id)))
        .await
        .unary(
            tonic::Request::new(Vec::new()),
            PathAndQuery::from_static("/probe.Probe/Hang"),
            Raw,
        )
        .await
        .unwrap_err();
    assert_eq!(answer.code(), tonic::Code::Aborted, "{answer:?}");
    assert_eq!(
        answer.message(),
        "desk stopped answering; the call may or may not have arrived"
    );
    assert_eq!(started.elapsed(), ANSWER_PATIENCE);
}

/// The limit is for the answer to begin once the request has gone: a
/// request whose body takes longer than the limit to send, as a large file
/// over a slow relay does, is answered; an answer that does not begin
/// within the limit of the last of it going out is aborted.
#[tokio::test(start_paused = true)]
async fn a_request_still_being_sent_is_not_waiting_for_its_answer() {
    let far = Far::new();
    let entrance = near(reaching(&far));
    let gap = ANSWER_PATIENCE * 2 / 3;
    let parts = futures_util::stream::unfold(0u8, move |sent| async move {
        (sent < 3).then_some(())?;
        tokio::time::sleep(gap).await;
        Some((vec![sent], sent + 1))
    });
    let started = tokio::time::Instant::now();
    let answer = client(&entrance, Some(wire::authority(&far.id)))
        .await
        .client_streaming(
            tonic::Request::new(parts),
            PathAndQuery::from_static("/probe.Probe/Count"),
            Raw,
        )
        .await
        .expect("answered once the slow request was all sent");
    assert_eq!(answer.into_inner(), vec![3]);
    assert!(started.elapsed() >= gap * 3, "{:?}", started.elapsed());

    // Sent slowly, then never answered: aborted the limit after the last
    // of it went out, not the limit after it set out.
    let parts = futures_util::stream::unfold(0u8, move |sent| async move {
        (sent < 2).then_some(())?;
        tokio::time::sleep(gap).await;
        Some((vec![sent], sent + 1))
    });
    let started = tokio::time::Instant::now();
    let answer = client(&entrance, Some(wire::authority(&far.id)))
        .await
        .client_streaming(
            tonic::Request::new(parts),
            PathAndQuery::from_static("/probe.Probe/Hang"),
            Raw,
        )
        .await
        .unwrap_err();
    assert_eq!(answer.code(), tonic::Code::Aborted, "{answer:?}");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= gap * 2 + ANSWER_PATIENCE && elapsed < gap * 3 + ANSWER_PATIENCE,
        "{elapsed:?}"
    );
}

/// A message the caller hands over whole, as a file is in memory on the
/// phone, that takes longer than the limit to cross a slow link is answered
/// once it has: the link taking it whole and then draining it would read
/// as the request having gone at once and its answer never beginning.
#[tokio::test(start_paused = true)]
async fn one_large_message_over_a_slow_link_is_not_waiting_for_its_answer() {
    // 3 MiB at 16 KiB every 250 ms is 48 s of upload.
    let far = Far::slow(Duration::from_millis(250));
    let entrance = near(reaching(&far));
    let message = vec![7u8; 3 << 20];
    let started = tokio::time::Instant::now();
    let answer = client(&entrance, Some(wire::authority(&far.id)))
        .await
        .unary(
            tonic::Request::new(message),
            PathAndQuery::from_static("/probe.Probe/Size"),
            Raw,
        )
        .await
        .expect("answered once the slow upload was all sent");
    assert_eq!(answer.into_inner(), (3u64 << 20).to_be_bytes().to_vec());
    let elapsed = started.elapsed();
    assert!(
        elapsed > ANSWER_PATIENCE,
        "the upload outlasted the limit: {elapsed:?}"
    );
}

#[tokio::test]
async fn a_link_failing_under_a_carried_stream_aborts_it() {
    let far = Far::new();
    let entrance = near(reaching(&far));
    let mut ticks = client(&entrance, Some(wire::authority(&far.id)))
        .await
        .server_streaming(
            tonic::Request::new(Vec::new()),
            PathAndQuery::from_static("/probe.Probe/Ticks"),
            Raw,
        )
        .await
        .unwrap()
        .into_inner();
    assert_eq!(ticks.next().await.unwrap().unwrap(), vec![0]);
    far.sever();
    let ended = loop {
        match ticks.next().await {
            // Ticks already on their way may still arrive.
            Some(Ok(_)) => {}
            Some(Err(status)) => break status,
            None => panic!("a stream cut under it ended as though it finished"),
        }
    };
    assert_eq!(ended.code(), tonic::Code::Aborted, "{ended:?}");
}

async fn second(entrance: &Entrance, far: HostId, marked: bool) -> Result<Vec<u8>, Status> {
    let request = match marked {
        true => wire::repeatable(b"hello".to_vec()),
        false => tonic::Request::new(b"hello".to_vec()),
    };
    client(entrance, Some(wire::authority(&far)))
        .await
        .unary(
            request,
            PathAndQuery::from_static("/probe.Probe/Second"),
            Raw,
        )
        .await
        .map(tonic::Response::into_inner)
}

/// The link fails once the call has arrived and before it is answered. One
/// marked as harmless to repeat goes again by itself and is answered; of any
/// other its caller hears that it may have arrived.
#[tokio::test]
async fn only_a_marked_call_goes_again_when_its_link_fails() {
    for marked in [true, false] {
        let mut far = Far::new();
        let entrance = near(reaching(&far));
        let (answer, ()) = tokio::join!(second(&entrance, far.id, marked), async {
            far.saw("second called").await;
            far.sever();
        });
        if marked {
            assert_eq!(answer.unwrap(), b"hello");
            far.saw("second called").await;
        } else {
            assert_eq!(answer.unwrap_err().code(), tonic::Code::Aborted);
        }
        assert!(far.events.try_recv().is_err());
    }
}

/// Its answer is lost with the host, which went by doing it.
#[tokio::test(start_paused = true)]
async fn a_call_its_host_went_by_doing_is_done() {
    let far = Far::new();
    let entrance = near(Going(reaching(&far)));
    let answer = client(&entrance, Some(wire::authority(&far.id)))
        .await
        .unary(
            wire::repeatable(b"hello".to_vec()),
            PathAndQuery::from_static("/probe.Probe/Hang"),
            Raw,
        )
        .await;
    assert_eq!(answer.unwrap().into_inner(), b"hello");
}

/// A host that has a call and goes on not answering while its link stands is
/// not asked again: it would only have it twice.
#[tokio::test(start_paused = true)]
async fn a_marked_call_nobody_answers_is_not_repeated_while_the_link_stands() {
    let far = Far::new();
    let entrance = near(reaching(&far));
    let started = tokio::time::Instant::now();
    let answer = client(&entrance, Some(wire::authority(&far.id)))
        .await
        .unary(
            wire::repeatable(Vec::new()),
            PathAndQuery::from_static("/probe.Probe/Hang"),
            Raw,
        )
        .await
        .unwrap_err();
    assert_eq!(answer.code(), tonic::Code::Aborted, "{answer:?}");
    assert_eq!(started.elapsed(), ANSWER_PATIENCE);
}

/// What the owner does not have it answers for itself, and the answer
/// passes through as it gave it: "unimplemented" with no words, which the
/// client library reads as "that device needs updating to do this".
#[tokio::test]
async fn a_method_the_owner_does_not_have_passes_through_as_unimplemented() {
    let far = Far::new();
    let entrance = near(reaching(&far));
    for path in ["/amux.experimental.Nothing1/Open", "/probe.Probe/Nothing"] {
        let answer = client(&entrance, Some(wire::authority(&far.id)))
            .await
            .unary(
                tonic::Request::new(Vec::new()),
                PathAndQuery::from_str(path).unwrap(),
                Raw,
            )
            .await
            .unwrap_err();
        assert_eq!(answer.code(), tonic::Code::Unimplemented, "{path}");
        assert_eq!(answer.message(), "", "{path}");
        assert!(
            link_layer::net_error::from_status(&answer).is_none(),
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_call_that_never_left_says_why() {
    let desk = HostId::from_u128(7);
    let cases = [
        (
            Unreached::Unreachable,
            tonic::Code::FailedPrecondition,
            Some(wire::ErrorReason::HostUnreachable),
        ),
        (
            Unreached::Lapsed,
            tonic::Code::PermissionDenied,
            Some(wire::ErrorReason::PaymentRequired),
        ),
        (Unreached::Revoked, tonic::Code::Unauthenticated, None),
    ];
    for (unreached, code, reason) in cases {
        let entrance = near(Hosts(HashMap::from([(desk, Err(unreached))])));
        let answer = who(&entrance, Some(wire::authority(&desk)))
            .await
            .unwrap_err();
        assert_eq!(answer.code(), code, "{unreached:?}");
        assert_eq!(
            link_layer::net_error::from_status(&answer).and_then(|error| error.reason()),
            reason,
            "{unreached:?}"
        );
        if unreached == Unreached::Revoked {
            assert!(link_layer::link::channels::says_revoked(&answer));
        }
    }
}

/// The router asks the carrier to be ready before every call it routes,
/// local ones included; the carrier waits for a host inside the call, so a
/// host that takes its time holds up nothing answered here.
#[tokio::test]
async fn a_host_being_reached_holds_up_no_call_answered_here() {
    let entrance = near(Stuck);
    let waiting = tokio::spawn({
        let mut grpc = client(&entrance, Some(wire::authority(&HostId::from_u128(7)))).await;
        async move {
            grpc.unary(
                tonic::Request::new(Vec::new()),
                PathAndQuery::from_static("/probe.Probe/Who"),
                Raw,
            )
            .await
        }
    });
    let answer = tokio::time::timeout(Duration::from_secs(10), who(&entrance, None))
        .await
        .expect("a local call is answered while another waits for its host")
        .unwrap();
    assert!(answer.starts_with("answered-by=near "), "{answer}");
    assert!(!waiting.is_finished());
    waiting.abort();
}

/// A link's entry has no router: a call that arrives from a paired host
/// addressed to a third host is answered here, never passed on, even with
/// a carrier able to reach that host.
#[tokio::test]
async fn a_call_arriving_on_a_link_for_a_third_host_is_answered_here() {
    let far = Far::new();
    let (events, _) = mpsc::unbounded_channel();
    let handlers = tonic::service::Routes::new(Probe {
        name: "near",
        events,
        called: Arc::default(),
    });
    let link = crate::api::entrance(&Weak::new(), Entry::Link, handlers);
    let mut grpc = client(&link, Some(wire::authority(&far.id))).await;
    let mut request = tonic::Request::new(Vec::new());
    request
        .extensions_mut()
        .insert(link_layer::transport::BoxedGrpcConnectInfo {
            auth: link_layer::transport::BoxedGrpcAuth::Trusted {
                peer: HostId::from_u128(9),
            },
            lower: None,
        });
    let answer = grpc
        .unary(request, PathAndQuery::from_static("/probe.Probe/Who"), Raw)
        .await
        .unwrap();
    let answer = String::from_utf8(answer.into_inner()).unwrap();
    assert!(answer.starts_with("answered-by=near "), "{answer}");
}

/// Every carried call leaves one line when it ends, a call its caller let
/// go of before any answer began included.
#[tokio::test]
async fn every_carried_call_leaves_one_line_when_it_ends() {
    let log = crate::link_log::captured::log();
    let far = Far::new();
    let entrance = near(reaching(&far));
    let desk = wire::authority(&far.id);
    who(&entrance, Some(desk.clone())).await.unwrap();
    who(&entrance, None).await.unwrap();
    let mut grpc = client(&entrance, Some(desk)).await;
    let hanging = grpc.unary(
        tonic::Request::new(Vec::new()),
        PathAndQuery::from_static("/probe.Probe/Hang"),
        Raw,
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), hanging)
            .await
            .is_err()
    );
    let lines: Vec<_> = log
        .carried(OWN)
        .into_iter()
        .filter(|call| call.peer == far.id)
        .collect();
    let ended: Vec<_> = lines
        .iter()
        .map(|call| (call.method.as_str(), call.outcome, call.code))
        .collect();
    assert_eq!(
        ended,
        [
            ("/probe.Probe/Who", CarriedOutcome::Answered, 0),
            (
                "/probe.Probe/Hang",
                CarriedOutcome::Dropped,
                tonic::Code::Cancelled as i32
            ),
        ]
    );
}
