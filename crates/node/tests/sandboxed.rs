//! What a sandbox may ask of a device that controls it, over a real link.
//! An agent has the run of the machine it is on, so every call a sandbox
//! makes may be an agent's own, whatever it says of itself.

use node::{Role, Starter};
use prost::Message as _;
use prost_types::FileDescriptorSet;
use tonic::codegen::http::uri::PathAndQuery;
use tonic::metadata::MetadataValue;
use tonic::transport::Channel;
use tonic::{Code, Request};

use crate::peer_server::Pair;

/// What `path` answers a call from `channel` for `caller` with no message
/// in it: a refusal comes before any reading of one, and hundreds of small
/// ones left unread would have the connection closed as a flood.
async fn call(channel: &Channel, path: &str, caller: Option<&wire::Caller>) -> Option<Code> {
    let mut grpc = tonic::client::Grpc::new(channel.clone());
    grpc.ready().await.unwrap();
    let request = by(futures_util::stream::empty(), caller);
    grpc.streaming(
        request,
        PathAndQuery::try_from(path.to_owned()).unwrap(),
        tonic_prost::ProstCodec::<(), ()>::default(),
    )
    .await
    .err()
    .map(|status| status.code())
}

fn by<T>(message: T, caller: Option<&wire::Caller>) -> Request<T> {
    let mut request = Request::new(message);
    if let Some(caller) = caller {
        request.metadata_mut().insert_bin(
            wire::CALLER_HEADER,
            MetadataValue::from_bytes(&caller.encode_to_vec()),
        );
    }
    request
}

fn device(name: &str, edge: &node::Edge) -> wire::SharedDevice {
    wire::SharedDevice {
        name: name.into(),
        pubkey: edge.public_key().to_vec(),
        ..wire::SharedDevice::default()
    }
}

/// Every call there is, by path.
fn every_path() -> Vec<String> {
    let set = FileDescriptorSet::decode(wire::DESCRIPTOR_SET).unwrap();
    set.file
        .iter()
        .flat_map(|file| {
            file.service.iter().flat_map(|service| {
                service.method.iter().map(|method| {
                    format!("/{}.{}/{}", file.package(), service.name(), method.name())
                })
            })
        })
        .collect()
}

/// The laptop, once the desk holds it to be a sandbox, reaches only the
/// desk's agent it was started for: with a message of an agent's, a
/// report, or a read of that agent's files. Every other call there is, for
/// whoever it says it is made, is refused before a handler sees it.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_reaches_only_the_agent_that_started_it() {
    let pair = Pair::new().await;
    let coder = pair.coder.id.as_bytes().to_vec();
    pair.laptop_edge
        .assign(
            pair.desk_runtime.host(),
            device("desk", &pair.desk_edge),
            Role::Controller,
        )
        .await
        .unwrap();
    pair.desk_edge
        .assign(
            pair.laptop_runtime.host(),
            device("box", &pair.laptop_edge),
            Role::Sandbox {
                started_for: Some(Starter::new(pair.desk_runtime.host(), pair.coder.id)),
            },
        )
        .await
        .unwrap();
    let desk = pair
        .laptop_edge
        .channel(pair.desk_runtime.host())
        .await
        .unwrap();
    let person = wire::Caller::person("terminal");
    let notes = wire::Caller::agent(
        pair.notes.id.as_bytes().to_vec(),
        "notes",
        1,
        "claude",
        Some("auto".into()),
    );

    let paths = every_path();
    assert!(paths.iter().any(|path| path.ends_with("/CreateAgent")));
    for path in &paths {
        let may = [
            "/amux.v1.PeerService/DeliverReport",
            "/amux.v1.PeerService/FetchBlob",
            "/amux.v1.AgentService/SendMessage",
        ]
        .contains(&path.as_str());
        for caller in [None, Some(&notes), Some(&person)] {
            if may && caller != Some(&person) {
                continue;
            }
            assert_eq!(
                call(&desk, path, caller).await,
                Some(Code::PermissionDenied),
                "{path} for {caller:?}"
            );
        }
    }

    let mut acts = wire::agent_service_client(desk.clone());
    let mut peer = wire::peer_service_client(desk.clone());
    let message = |to: &[u8]| wire::SendMessageRequest {
        agent_id: to.to_vec(),
        id: uuid::Uuid::new_v4().as_bytes().to_vec(),
        message: Some(wire::MessageBody {
            text: "done".into(),
            attachments: Vec::new(),
        }),
    };
    let blob = |of: &[u8]| wire::FetchBlobRequest {
        agent_id: of.to_vec(),
        hash: vec![7; 32],
    };
    let another = [9; 16];
    let sent = acts
        .send_message(by(message(&another), Some(&notes)))
        .await
        .unwrap_err();
    assert_eq!(sent.code(), Code::PermissionDenied, "{sent:?}");
    let read = peer.fetch_blob(blob(&another)).await.err().unwrap();
    assert_eq!(read.code(), Code::PermissionDenied, "{read:?}");

    acts.send_message(by(message(&coder), Some(&notes)))
        .await
        .expect("the agent that started it is told");
    let read = peer.fetch_blob(blob(&coder)).await.err().unwrap();
    assert_eq!(
        read.code(),
        Code::NotFound,
        "asked, and not there: {read:?}"
    );
    pair.stop().await;
}
