//! `amux internal browser` against a real daemon, as the browser extension
//! drives it: the profiles from the front door, the live fleet stream, a
//! screenshot stored with an agent, a page review sent to it, and the review
//! read back from its chat; and a call addressed to an unknown host routed
//! through the carrier. A call carried to a paired host through the bridge is
//! the testnet's analytics story, which has the pair.

#![cfg(not(windows))] // out of scope on Windows: the browser extension's native host

use std::process::Stdio;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use client::{Installation, Surface};
use provider_fakes::Step;
use serde_json::{Value, json};
use support::created_id;
use support::desk::{Desk, LONG_GRACE_SECS};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::{ChildStdin, ChildStdout};

use crate::support;

struct Bridge {
    input: ChildStdin,
    output: ChildStdout,
    next: u64,
    _child: tokio::process::Child,
}

impl Bridge {
    fn start(desk: &Desk) -> Bridge {
        let mut child = desk
            .command(&["internal", "browser", "chrome-extension://test/"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the bridge starts");
        Bridge {
            input: child.stdin.take().unwrap(),
            output: child.stdout.take().unwrap(),
            next: 1,
            _child: child,
        }
    }

    async fn send(&mut self, frame: &Value) {
        let bytes = serde_json::to_vec(frame).unwrap();
        self.input
            .write_all(&(bytes.len() as u32).to_ne_bytes())
            .await
            .unwrap();
        self.input.write_all(&bytes).await.unwrap();
        self.input.flush().await.unwrap();
    }

    async fn read(&mut self) -> Value {
        let read = async {
            let mut length = [0u8; 4];
            self.output.read_exact(&mut length).await.unwrap();
            let length = u32::from_ne_bytes(length) as usize;
            assert!(length < 1024 * 1024, "a frame over a browser's 1 MB limit");
            let mut frame = vec![0; length];
            self.output.read_exact(&mut frame).await.unwrap();
            serde_json::from_slice(&frame).unwrap()
        };
        tokio::time::timeout(support::PATIENCE, read)
            .await
            .expect("the bridge answers")
    }

    /// Sends one unary op and returns its `ok` value or `error` payload.
    async fn request(&mut self, mut body: Value) -> Result<Value, Value> {
        let id = self.next;
        self.next += 1;
        body["id"] = json!(id);
        self.send(&body).await;
        let frame = self.read().await;
        assert_eq!(frame["id"], json!(id), "{frame}");
        if let Some(ok) = frame.get("ok") {
            Ok(ok.clone())
        } else if let Some(error) = frame.get("error") {
            Err(error.clone())
        } else {
            panic!("unexpected unary answer: {frame}");
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_extension_sends_a_page_review_through_the_bridge() {
    let desk = Desk::new(
        false,
        LONG_GRACE_SECS,
        node::version(),
        "http://127.0.0.1:9/",
        vec![
            Step::Text {
                chunks: vec!["ready".to_owned()],
            },
            Step::TurnEnd,
            Step::Text {
                chunks: vec!["seen".to_owned()],
            },
            Step::TurnEnd,
        ],
    );
    desk.run(&["server", "start"]).await;
    let work = desk.work.to_string_lossy().into_owned();
    let created = desk
        .run(&[
            "new", "claude", "--name", "site", "--cwd", &work, "--prompt", "start",
        ])
        .await;
    let agent = created_id(&created);
    let agent_hex = hex(&agent);

    let mut bridge = Bridge::start(&desk);
    let hello = bridge.read().await;
    assert_eq!(hello["hello"]["version"], json!(node::version()));
    assert_eq!(hello["hello"]["framing"], json!(3));

    let profiles = bridge
        .request(json!({ "op": "listProfiles" }))
        .await
        .unwrap();
    let profile = profiles[0]["id"].as_str().unwrap().to_owned();

    // Subscribe to the fleet: the first event carries localHost, agents, and
    // folders once caught up.
    let stream_id = bridge.next;
    bridge.next += 1;
    bridge
        .send(&json!({ "id": stream_id, "op": "subscribeFleet", "profile": profile }))
        .await;
    let first = bridge.read().await;
    assert_eq!(first["id"], json!(stream_id), "{first}");
    let event = &first["event"];
    assert_eq!(event["caughtUp"], json!(true), "{first}");
    let local_host = event["localHost"].as_str().unwrap().to_owned();
    assert!(!local_host.is_empty(), "localHost populated: {first}");
    assert!(
        event["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["agent"] == json!(agent_hex) && row["name"] == json!("site")),
        "the created agent appears in the fleet snapshot: {first}"
    );
    bridge
        .send(&json!({ "id": stream_id, "cancel": true }))
        .await;
    loop {
        let frame = bridge.read().await;
        if frame["id"] == json!(stream_id)
            && let Some(end) = frame.get("end")
        {
            assert_eq!(
                end["code"],
                json!(1),
                "a cancelled stream ends cancelled: {frame}"
            );
            break;
        }
    }

    // A screenshot larger than gRPC's default 4 MiB message goes in through
    // putBlob and lands intact on the daemon.
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend((0..5_000_000u32).map(|n| (n % 251) as u8));
    let stored = bridge
        .request(json!({
            "op": "putBlob",
            "profile": profile,
            "host": local_host,
            "agent": agent_hex,
            "name": "region-1.png",
            "mime": "image/png",
            "bytes": STANDARD.encode(&png),
        }))
        .await
        .unwrap();
    let image: wire::BlobRef = serde_json::from_value(stored).unwrap();
    assert_eq!(image.name, "region-1.png");

    // Verify via the client library that the 5 MB blob is stored intact.
    let door = Installation::connect(&desk.socket, Surface::Terminal)
        .await
        .unwrap();
    let profile_row = door.list_profiles().await.unwrap().remove(0);
    let client = door.open_profile(&profile_row).await.unwrap();
    let fetched = client
        .sessions()
        .get_blob(&agent, &image.hash)
        .await
        .unwrap();
    assert_eq!(fetched, png, "the 5 MB blob is stored intact");

    let review = wire::PageReview {
        url: "http://localhost:5173/pricing".into(),
        title: "Pricing".into(),
        comments: vec![
            wire::PageComment {
                text: "Say annual".into(),
                element: Some(wire::PageElement {
                    selector: "#pricing h2".into(),
                    text: "Monthly pricing".into(),
                    source: "src/Pricing.tsx:12".into(),
                }),
                quote: "Monthly".into(),
                image: None,
            },
            wire::PageComment {
                text: "Too much space".into(),
                element: Some(wire::PageElement {
                    selector: "main > section".into(),
                    ..Default::default()
                }),
                quote: String::new(),
                image: Some(image),
            },
        ],
    };
    let verdict = bridge
        .request(json!({
            "op": "sendPrompt",
            "profile": profile,
            "host": local_host,
            "agent": agent_hex,
            "text": "Fix these \u{FFFC}",
            "pages": [review],
            "texts": [],
        }))
        .await
        .unwrap();
    assert_eq!(
        verdict["accepted"],
        json!(true),
        "the review was accepted: {verdict}"
    );

    let deadline = tokio::time::Instant::now() + support::PATIENCE;
    let sent = loop {
        let listed = client
            .sessions()
            .list_entries(&agent, None, 50)
            .await
            .unwrap();
        if let Some(item) = listed
            .entries
            .into_iter()
            .flat_map(|entry| match entry.of {
                Some(wire::entry::Of::Item(item)) => vec![item],
                Some(wire::entry::Of::Turn(turn)) => turn.shown,
                None => Vec::new(),
            })
            .find(|item| item.text.starts_with("Fix these"))
        {
            break item;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the review never reached the chat"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert_eq!(
        sent.attachments,
        [wire::Attachment {
            of: Some(wire::attachment::Of::Page(review)),
            ..Default::default()
        }]
    );

    // Addressed to a host the node does not know, putBlob goes to the carrier,
    // which says the host cannot be reached.
    let stranger = hex(uuid::Uuid::new_v4().as_bytes());
    let carried = bridge
        .request(json!({
            "op": "putBlob",
            "profile": profile,
            "host": stranger,
            "agent": agent_hex,
            "name": "x.png",
            "mime": "image/png",
            "bytes": STANDARD.encode(b"\x89PNG\r\n\x1a\nsmall"),
        }))
        .await
        .expect_err("no host to carry it to");
    assert_eq!(
        carried["code"],
        json!(tonic::Code::FailedPrecondition as i32),
        "{carried}"
    );

    // An invalid host id (not 16 bytes) is refused with InvalidArgument.
    let refused = bridge
        .request(json!({
            "op": "putBlob",
            "profile": profile,
            "host": "deadbeef",
            "agent": agent_hex,
            "name": "x.png",
            "mime": "image/png",
            "bytes": STANDARD.encode(b"hi"),
        }))
        .await
        .expect_err("not a 16-byte host id");
    assert_eq!(
        refused["code"],
        json!(tonic::Code::InvalidArgument as i32),
        "{refused}"
    );
}
