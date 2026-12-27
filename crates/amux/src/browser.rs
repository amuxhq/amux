//! `amux internal browser`: the browser extension's way to amux.
//!
//! A browser starts this command itself, through native messaging, when the
//! extension connects, and talks to it over stdin and stdout: each message is
//! a 4-byte length in native byte order and that many bytes of JSON.
//!
//! This command owns the typed `amux.v1` client calls and the `ui-state` /
//! `ui-view` fleet projection on behalf of the extension, so the extension
//! ships pure JavaScript/TypeScript with zero WebAssembly and speaks five
//! high-level JSON operations:
//!
//! ```text
//! {"id": 1, "op": "listProfiles"}
//! {"id": 2, "op": "subscribeFleet", "profile": "<hex>"}
//! {"id": 3, "op": "createAgent", "profile": "<hex>", "cwd": "...", "provider"?: "...", "agent"?: "<hex>"}
//! {"id": 4, "op": "putBlob", "profile": "<hex>", "host": "<hex>", "agent": "<hex>", "name": "...", "mime": "...", "bytes": "<base64>"}
//! {"id": 5, "op": "sendPrompt", "profile": "<hex>", "host": "<hex>", "agent": "<hex>", "inputId"?: "<hex>", "text": "...", "pages"?: [...], "texts"?: [...]}
//! {"id": 2, "cancel": true}
//! ```
//!
//! and this command answers with
//!
//! ```text
//! {"hello": {"version": "0.11.0", "framing": 3}}       once, first
//! {"id": 1, "ok": ...}                                 unary answer
//! {"id": 1, "error": {"code": 14, "message": "..."}}   unary error
//! {"id": 2, "event": {"caughtUp": true, "localHost": "...", "agents": [...], "folders": [...]}}
//! {"id": 2, "end": {"code": 0, "message": ""}}         stream end
//! ```
//!
//! A cancelled stream ends with gRPC's "cancelled" (1). Every RPC uses
//! [`client::Client`] with [`Surface::Browser`], so the node counts the
//! browser surface and carries calls addressed to a paired host to that host.
//! A browser's own arguments (the extension's origin, and on Windows a window
//! handle) are accepted and ignored.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use client::{Client, Installation, RpcError, Surface};
use futures_util::StreamExt as _;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::sync::{Mutex, mpsc};
use ui_state::{FleetMsg, FleetState};

/// The largest frame read from the extension. A browser sends at most
/// 64 MiB; an attachment is at most 64 MiB of its own bytes, which base64
/// and the JSON around it make larger, so the limit allows for both.
const MOST_IN: u32 = 96 * 1024 * 1024;

/// Maximum serialized size of one host-to-extension frame. Chrome refuses any
/// native-messaging frame over 1 MiB from the host; keeping each `event`
/// frame below 768 KiB leaves generous headroom for envelope overhead.
const MAX_OUT: usize = 768 * 1024;

/// The revision of the framing this bridge speaks, sent in its greeting.
/// Revision 3 speaks high-level JSON operations instead of raw gRPC frames.
pub const FRAMING: u32 = 3;

/// Where the sockets are.
#[derive(Clone, Debug)]
pub struct Sockets {
    pub front_door: PathBuf,
}

/// Runs the bridge on this process's stdin and stdout until the browser
/// closes stdin.
pub async fn run(sockets: Sockets) -> Result<()> {
    serve(tokio::io::stdin(), tokio::io::stdout(), sockets).await
}

#[derive(Debug, Deserialize)]
struct FrameHeader {
    id: u64,
    #[serde(default)]
    cancel: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request {
    ListProfiles,
    SubscribeFleet {
        profile: String,
    },
    CreateAgent {
        profile: String,
        cwd: String,
        #[serde(default)]
        provider: Option<String>,
        #[serde(default)]
        agent: Option<String>,
    },
    PutBlob {
        profile: String,
        host: String,
        agent: String,
        name: String,
        mime: String,
        bytes: String,
    },
    SendPrompt {
        profile: String,
        host: String,
        agent: String,
        #[serde(default, rename = "inputId")]
        input_id: Option<String>,
        text: String,
        #[serde(default)]
        pages: Vec<wire::PageReview>,
        #[serde(default)]
        texts: Vec<Snippet>,
    },
}

/// Text sent from a page: a selection, or a page's or link's address.
#[derive(Debug, Deserialize)]
struct Snippet {
    name: String,
    text: String,
}

/// Serves the bridge over `input` and `output`.
pub async fn serve<R, W>(mut input: R, output: W, sockets: Sockets) -> Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (frames, mut queued) = mpsc::unbounded_channel::<Value>();
    let writer = tokio::spawn(async move {
        let mut output = output;
        while let Some(frame) = queued.recv().await {
            if write_frame(&mut output, &frame).await.is_err() {
                break;
            }
        }
    });
    let _ = frames.send(json!({ "hello": { "version": node::version(), "framing": FRAMING } }));
    let state = Arc::new(BridgeState::new(sockets));
    let mut calls: HashMap<u64, tokio::task::AbortHandle> = HashMap::new();
    loop {
        let frame = match read_frame(&mut input).await {
            Ok(Some(frame)) => frame,
            Ok(None) => break,
            Err(error) => {
                eprintln!("amux internal browser: {error:#}");
                break;
            }
        };
        calls.retain(|_, call| !call.is_finished());
        let header: FrameHeader = match serde_json::from_slice(&frame) {
            Ok(header) => header,
            Err(error) => {
                eprintln!("amux internal browser: a frame that does not read: {error}");
                continue;
            }
        };
        let id = header.id;
        if header.cancel {
            if let Some(call) = calls.remove(&id) {
                call.abort();
                let _ = frames.send(stream_end(id, &tonic::Status::cancelled("cancelled")));
            }
            continue;
        }
        let request: Request = match serde_json::from_slice(&frame) {
            Ok(request) => request,
            Err(error) => {
                let status = tonic::Status::invalid_argument(format!(
                    "a request that does not read: {error}"
                ));
                let _ = frames.send(unary_error(id, &status));
                continue;
            }
        };
        let frames = frames.clone();
        let state = state.clone();
        let task = tokio::spawn(async move {
            match request {
                Request::SubscribeFleet { profile } => {
                    let status = match subscribe_fleet(&state, &profile, id, &frames).await {
                        Ok(()) => tonic::Status::ok(""),
                        Err(status) => status,
                    };
                    let _ = frames.send(stream_end(id, &status));
                }
                unary => {
                    let frame = match handle_unary(&state, unary).await {
                        Ok(ok) => json!({ "id": id, "ok": ok }),
                        Err(status) => unary_error(id, &status),
                    };
                    let _ = frames.send(frame);
                }
            }
        });
        calls.insert(id, task.abort_handle());
    }
    for (_, call) in calls {
        call.abort();
    }
    drop(frames);
    let _ = writer.await;
    Ok(())
}

async fn handle_unary(state: &BridgeState, request: Request) -> Result<Value, tonic::Status> {
    match request {
        Request::ListProfiles => {
            let profiles = state
                .door()
                .await?
                .list_profiles()
                .await
                .map_err(RpcError::into_status)?;
            Ok(Value::Array(
                profiles
                    .into_iter()
                    .map(|profile| {
                        json!({
                            "id": hex(&profile.id),
                            "label": profile.label,
                            "email": profile.email,
                            "accountName": profile.account_name,
                        })
                    })
                    .collect(),
            ))
        }
        Request::CreateAgent {
            profile,
            cwd,
            provider,
            agent,
        } => {
            let client = state.client(&profile).await?;
            let local_host = client
                .admin()
                .get_device_identity()
                .await
                .map_err(RpcError::into_status)?
                .host_id;
            let provider = state
                .offered_provider(&profile, &client, &local_host, provider.as_deref())
                .await?;
            let agent_id = match agent {
                Some(agent) => unhex(&agent)?,
                None => uuid::Uuid::new_v4().as_bytes().to_vec(),
            };
            let request = wire::CreateAgentRequest {
                agent_id,
                folder: cwd,
                ..app_core::create_request(&provider, &app_core::NewAgentChoices::default())
            };
            let created = client
                .host(&local_host)
                .agents()
                .create(request)
                .await
                .map_err(RpcError::into_status)?;
            Ok(json!({
                "host": hex(&created.host_id),
                "agent": hex(&created.agent_id),
            }))
        }
        Request::PutBlob {
            profile,
            host,
            agent,
            name,
            mime,
            bytes,
        } => {
            let client = state.client(&profile).await?;
            let host_id = unhex(&host)?;
            let agent_id = unhex(&agent)?;
            let decoded = STANDARD
                .decode(&bytes)
                .map_err(|_| tonic::Status::invalid_argument("bytes are not base64"))?;
            let address = wire::AgentRef { host_id, agent_id };
            let blob = client
                .agent(&address)
                .put_blob(&name, &mime, decoded)
                .await
                .map_err(RpcError::into_status)?;
            serde_json::to_value(blob).map_err(|error| tonic::Status::internal(error.to_string()))
        }
        Request::SendPrompt {
            profile,
            host,
            agent,
            input_id,
            text,
            pages,
            texts,
        } => {
            let client = state.client(&profile).await?;
            let host_id = unhex(&host)?;
            let agent_id = unhex(&agent)?;
            let input_id = match input_id {
                Some(id) => unhex(&id)?,
                None => uuid::Uuid::new_v4().as_bytes().to_vec(),
            };
            let key = ui_state::AgentKey {
                host: host_id.clone(),
                agent: agent_id.clone(),
            };
            let kind = state.agent_kind(&profile, &client, &key).await?;
            let attachments = pages
                .into_iter()
                .map(wire::attachment::Of::Page)
                .chain(texts.into_iter().map(|snippet| {
                    wire::attachment::Of::Text(wire::InlineText {
                        name: snippet.name,
                        text: snippet.text,
                    })
                }))
                .map(|of| wire::Attachment {
                    of: Some(of),
                    ..Default::default()
                })
                .collect();
            let act = app_core::feed::inputs::Act::Prompt(wire::PromptInput {
                text,
                attachments,
                experimental: Default::default(),
            });
            let of = app_core::act_input(kind, act).ok_or_else(|| {
                tonic::Status::failed_precondition("an agent of a kind this build does not know")
            })?;
            let input = wire::Input::new(input_id, of);
            let address = wire::AgentRef { host_id, agent_id };
            let response = client
                .agent(&address)
                .send_input(input)
                .await
                .map_err(RpcError::into_status)?;
            Ok(verdict_json(response))
        }
        Request::SubscribeFleet { .. } => unreachable!("handled as a stream"),
    }
}

async fn subscribe_fleet(
    state: &BridgeState,
    profile: &str,
    id: u64,
    frames: &mpsc::UnboundedSender<Value>,
) -> Result<(), tonic::Status> {
    let client = state.client(profile).await?;
    // Without it every agent reads as another host's; the picker still works.
    let local_host = client
        .admin()
        .get_device_identity()
        .await
        .map(|identity| identity.host_id)
        .unwrap_or_default();
    let local_host_hex = hex(&local_host);
    let mut stream = client
        .inventory()
        .subscribe()
        .await
        .map_err(RpcError::into_status)?;
    let generation = state.reset_fleet(profile).await;
    while let Some(item) = stream.next().await {
        let event = match item {
            Ok(event) => event,
            Err(error) => {
                state.evict_client(profile).await;
                return Err(error.into_status());
            }
        };
        let event_frames = {
            let mut fleets = state.fleets.lock().await;
            let Some(entry) = fleets.get_mut(profile) else {
                break;
            };
            if entry.generation != generation {
                break;
            }
            entry.state.update(FleetMsg::Event(Box::new(event)));
            if entry.state.caught_up() {
                let (agents, folders) = fleet_rows(&entry.state, &local_host, profile);
                Some(fleet_event_frames(
                    id,
                    entry.state.caught_up(),
                    &local_host_hex,
                    agents,
                    folders,
                    MAX_OUT,
                ))
            } else {
                None
            }
        };
        if let Some(event_frames) = event_frames {
            for frame in event_frames {
                if frames.send(frame).is_err() {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

fn fleet_rows(state: &FleetState, local_host: &[u8], profile: &str) -> (Vec<Value>, Vec<Value>) {
    let view = app_core::fleet_view(state, local_host, &HashMap::new(), &|_| true);
    let mut agents = Vec::new();
    for section in view.sections {
        for row in section.rows {
            let card = row.card;
            agents.push(json!({
                "profile": profile,
                "host": hex(&card.agent.host),
                "agent": hex(&card.agent.agent),
                "name": card.name,
                "handle": card.handle,
                "hostName": card.host,
                "cwd": card.folder,
                "repository": card.repository.map(|repository| repository.name).unwrap_or_default(),
                "closed": section.kind == app_core::SectionKind::Closed,
                "needsYou": card.attention == ui_state::Attention::NeedsYou,
                "local": card.agent.host == local_host,
            }));
        }
    }
    let folders: Vec<Value> = state
        .host(local_host)
        .map_or(&[][..], |host| &host.folders)
        .iter()
        .map(|folder| {
            json!({
                "profile": profile,
                "path": folder.path,
                "name": folder.name,
            })
        })
        .collect();
    (agents, folders)
}

/// Splits a fleet snapshot into one or more `event` frames, each serialized
/// below `max_bytes` so large fleets never trip Chrome's 1 MiB host-to-
/// extension native-messaging frame limit. All frames except the last carry
/// `"more": true`.
fn fleet_event_frames(
    id: u64,
    caught_up: bool,
    local_host_hex: &str,
    agents: Vec<Value>,
    folders: Vec<Value>,
    max_bytes: usize,
) -> Vec<Value> {
    let make_frame = |agents: Vec<Value>, folders: Vec<Value>, more: bool| {
        let mut event = json!({
            "caughtUp": caught_up,
            "localHost": local_host_hex,
            "agents": agents,
            "folders": folders,
        });
        if more {
            event["more"] = json!(true);
        }
        json!({ "id": id, "event": event })
    };

    let base_bytes = serde_json::to_vec(&make_frame(Vec::new(), Vec::new(), true))
        .map(|bytes| bytes.len())
        .unwrap_or(128);
    let mut frames = Vec::new();
    let mut cur_agents = Vec::new();
    let mut cur_folders = Vec::new();
    let mut cur_bytes = base_bytes;

    for agent in agents {
        let row_bytes = serde_json::to_vec(&agent)
            .map(|bytes| bytes.len() + 1)
            .unwrap_or(0);
        if (!cur_agents.is_empty() || !cur_folders.is_empty()) && cur_bytes + row_bytes > max_bytes
        {
            frames.push(make_frame(
                std::mem::take(&mut cur_agents),
                std::mem::take(&mut cur_folders),
                true,
            ));
            cur_bytes = base_bytes;
        }
        cur_bytes += row_bytes;
        cur_agents.push(agent);
    }

    for folder in folders {
        let row_bytes = serde_json::to_vec(&folder)
            .map(|bytes| bytes.len() + 1)
            .unwrap_or(0);
        if (!cur_agents.is_empty() || !cur_folders.is_empty()) && cur_bytes + row_bytes > max_bytes
        {
            frames.push(make_frame(
                std::mem::take(&mut cur_agents),
                std::mem::take(&mut cur_folders),
                true,
            ));
            cur_bytes = base_bytes;
        }
        cur_bytes += row_bytes;
        cur_folders.push(folder);
    }

    frames.push(make_frame(cur_agents, cur_folders, false));
    frames
}

fn verdict_json(response: wire::SendInputResponse) -> Value {
    match response.of {
        Some(wire::send_input_response::Of::Accepted(accepted)) => {
            json!({ "accepted": true, "queued": accepted.queued })
        }
        Some(wire::send_input_response::Of::Rejected(rejected)) => json!({
            "accepted": false,
            "refusal": rejected.refusal().as_str_name(),
            "detail": rejected.detail,
        }),
        None => json!({ "accepted": false }),
    }
}

fn unary_error(id: u64, status: &tonic::Status) -> Value {
    json!({
        "id": id,
        "error": {
            "code": status.code() as i32,
            "message": status.message(),
        }
    })
}

fn stream_end(id: u64, status: &tonic::Status) -> Value {
    json!({
        "id": id,
        "end": {
            "code": status.code() as i32,
            "message": status.message(),
        }
    })
}

struct ProfileFleet {
    generation: u64,
    state: FleetState,
}

/// Shared connections and per-profile fleet state kept across calls on one
/// native-messaging session.
struct BridgeState {
    sockets: Sockets,
    door: Mutex<Option<Installation>>,
    clients: Mutex<HashMap<String, Client>>,
    fleets: Mutex<HashMap<String, ProfileFleet>>,
    next_generation: AtomicU64,
}

impl BridgeState {
    fn new(sockets: Sockets) -> BridgeState {
        BridgeState {
            sockets,
            door: Mutex::new(None),
            clients: Mutex::new(HashMap::new()),
            fleets: Mutex::new(HashMap::new()),
            next_generation: AtomicU64::new(1),
        }
    }

    async fn door(&self) -> Result<Installation, tonic::Status> {
        let mut door = self.door.lock().await;
        if let Some(open) = door.as_ref() {
            return Ok(open.clone());
        }
        let open = Installation::connect(&self.sockets.front_door, Surface::Browser)
            .await
            .map_err(RpcError::into_status)?;
        *door = Some(open.clone());
        Ok(open)
    }

    async fn client(&self, profile: &str) -> Result<Client, tonic::Status> {
        if let Some(client) = self.clients.lock().await.get(profile).cloned() {
            return Ok(client);
        }
        let door = self.door().await?;
        let profiles = door.list_profiles().await.map_err(RpcError::into_status)?;
        let found = profiles
            .into_iter()
            .find(|candidate| hex(&candidate.id) == profile)
            .ok_or_else(|| tonic::Status::not_found(format!("no profile {profile}")))?;
        let client = door
            .open_profile(&found)
            .await
            .map_err(RpcError::into_status)?;
        self.clients
            .lock()
            .await
            .insert(profile.to_owned(), client.clone());
        Ok(client)
    }

    async fn evict_client(&self, profile: &str) {
        self.clients.lock().await.remove(profile);
    }

    async fn reset_fleet(&self, profile: &str) -> u64 {
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        self.fleets.lock().await.insert(
            profile.to_owned(),
            ProfileFleet {
                generation,
                state: FleetState::new(),
            },
        );
        generation
    }

    async fn snapshot_fleet(&self, client: &Client) -> Result<FleetState, tonic::Status> {
        let mut stream = client
            .inventory()
            .subscribe()
            .await
            .map_err(RpcError::into_status)?;
        let mut fleet = FleetState::new();
        while let Some(item) = stream.next().await {
            let event = item.map_err(RpcError::into_status)?;
            fleet.update(FleetMsg::Event(Box::new(event)));
            if fleet.caught_up() {
                break;
            }
        }
        Ok(fleet)
    }

    async fn offered_provider(
        &self,
        profile: &str,
        client: &Client,
        local_host: &[u8],
        requested: Option<&str>,
    ) -> Result<String, tonic::Status> {
        let pick = |fleet: &FleetState| -> Option<String> {
            let host = fleet.host(local_host)?;
            let offered = match requested {
                Some(name) => host.provider(name),
                None => host.providers.first(),
            }?;
            Some(offered.provider.clone())
        };
        if let Some(found) = self
            .fleets
            .lock()
            .await
            .get(profile)
            .and_then(|entry| pick(&entry.state))
        {
            return Ok(found);
        }
        let snapshot = self.snapshot_fleet(client).await?;
        pick(&snapshot).ok_or_else(|| {
            tonic::Status::failed_precondition(match requested {
                Some(name) => format!("this device does not offer {name}"),
                None => "this device offers no agent yet".to_owned(),
            })
        })
    }

    async fn agent_kind(
        &self,
        profile: &str,
        client: &Client,
        key: &ui_state::AgentKey,
    ) -> Result<wire::Kind, tonic::Status> {
        if let Some(kind) = self
            .fleets
            .lock()
            .await
            .get(profile)
            .and_then(|entry| entry.state.agent(key).map(|agent| agent.kind()))
        {
            return Ok(kind);
        }
        let snapshot = self.snapshot_fleet(client).await?;
        snapshot
            .agent(key)
            .map(|agent| agent.kind())
            .ok_or_else(|| tonic::Status::not_found("no such agent in the fleet"))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, tonic::Status> {
    let invalid = || tonic::Status::invalid_argument(format!("{text:?} is not hex"));
    if !text.len().is_multiple_of(2) {
        return Err(invalid());
    }
    (0..text.len())
        .step_by(2)
        .map(|at| {
            text.get(at..at + 2)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or_else(invalid)
        })
        .collect()
}

async fn read_frame<R: AsyncRead + Unpin>(input: &mut R) -> Result<Option<Vec<u8>>> {
    let mut length = [0u8; 4];
    match input.read_exact(&mut length).await {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let length = u32::from_ne_bytes(length);
    anyhow::ensure!(length <= MOST_IN, "a frame of {length} bytes is too large");
    let mut frame = vec![0; length as usize];
    input
        .read_exact(&mut frame)
        .await
        .context("reading a frame")?;
    Ok(Some(frame))
}

async fn write_frame<W: AsyncWrite + Unpin>(output: &mut W, frame: &Value) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(frame).map_err(std::io::Error::other)?;
    let length = u32::try_from(bytes.len()).map_err(std::io::Error::other)?;
    output.write_all(&length.to_ne_bytes()).await?;
    output.write_all(&bytes).await?;
    output.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames are a native-order length and that much JSON, both ways.
    #[tokio::test]
    async fn frames_round_trip() {
        let (mut ours, theirs) = tokio::io::duplex(1024);
        let (mut theirs_in, mut theirs_out) = tokio::io::split(theirs);
        write_frame(&mut ours, &json!({"id": 3, "cancel": true}))
            .await
            .unwrap();
        let frame = read_frame(&mut theirs_in).await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&frame).unwrap(),
            json!({"id": 3, "cancel": true})
        );
        theirs_out.write_all(&[1, 0]).await.unwrap();
        drop(theirs_out);
        drop(theirs_in);
        let mut ours = ours;
        assert!(read_frame(&mut ours).await.unwrap().is_none());
    }

    /// With nothing listening, a request ends unavailable rather than taking
    /// the bridge down, and the bridge greets first and stops when its
    /// input closes.
    #[tokio::test]
    async fn a_request_with_no_daemon_errors_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let (mut browser, bridge) = tokio::io::duplex(64 * 1024);
        let (bridge_in, bridge_out) = tokio::io::split(bridge);
        let sockets = Sockets {
            front_door: dir.path().join("amux.sock"),
        };
        let served = tokio::spawn(serve(bridge_in, bridge_out, sockets));
        let hello = read_frame(&mut browser).await.unwrap().unwrap();
        let hello: Value = serde_json::from_slice(&hello).unwrap();
        assert_eq!(hello["hello"]["version"], json!(node::version()));
        assert_eq!(hello["hello"]["framing"], json!(FRAMING));
        write_frame(&mut browser, &json!({"id": 1, "op": "listProfiles"}))
            .await
            .unwrap();
        let ended = read_frame(&mut browser).await.unwrap().unwrap();
        let ended: Value = serde_json::from_slice(&ended).unwrap();
        assert_eq!(ended["id"], json!(1));
        assert_eq!(
            ended["error"]["code"],
            json!(tonic::Code::Unavailable as i32)
        );
        drop(browser);
        served.await.unwrap().unwrap();
    }

    /// An unknown or malformed operation answers with InvalidArgument and
    /// keeps the bridge running.
    #[tokio::test]
    async fn an_unknown_op_answers_invalid_argument() {
        let dir = tempfile::tempdir().unwrap();
        let (mut browser, bridge) = tokio::io::duplex(64 * 1024);
        let (bridge_in, bridge_out) = tokio::io::split(bridge);
        let sockets = Sockets {
            front_door: dir.path().join("amux.sock"),
        };
        let served = tokio::spawn(serve(bridge_in, bridge_out, sockets));
        read_frame(&mut browser).await.unwrap().unwrap();
        write_frame(&mut browser, &json!({"id": 7, "op": "nope"}))
            .await
            .unwrap();
        let ended = read_frame(&mut browser).await.unwrap().unwrap();
        let ended: Value = serde_json::from_slice(&ended).unwrap();
        assert_eq!(ended["id"], json!(7));
        assert_eq!(
            ended["error"]["code"],
            json!(tonic::Code::InvalidArgument as i32)
        );
        drop(browser);
        served.await.unwrap().unwrap();
    }

    /// `unhex` decodes lowercase and uppercase hex and refuses odd lengths or
    /// non-hex characters.
    #[test]
    fn unhex_round_trips_and_rejects_bad_input() {
        assert_eq!(unhex("0a1bff").unwrap(), vec![0x0a, 0x1b, 0xff]);
        assert_eq!(hex(&[0x0a, 0x1b, 0xff]), "0a1bff");
        assert_eq!(
            unhex("abc").unwrap_err().code(),
            tonic::Code::InvalidArgument
        );
        assert_eq!(
            unhex("zz").unwrap_err().code(),
            tonic::Code::InvalidArgument
        );
    }

    /// `verdict_json` formats accepted and rejected SendInputResponse values.
    #[test]
    fn verdict_json_formats_accepted_and_rejected() {
        assert_eq!(
            verdict_json(wire::SendInputResponse {
                of: Some(wire::send_input_response::Of::Accepted(wire::Accepted {
                    queued: true,
                    repeated: false
                })),
            }),
            json!({ "accepted": true, "queued": true })
        );
        assert_eq!(
            verdict_json(wire::SendInputResponse {
                of: Some(wire::send_input_response::Of::Rejected(wire::Rejected {
                    refusal: wire::Refusal::NotQueued as i32,
                    detail: Some("stopped".into()),
                })),
            }),
            json!({ "accepted": false, "refusal": "REFUSAL_NOT_QUEUED", "detail": "stopped" })
        );
    }

    /// A fleet whose rows exceed `max_bytes` splits across multiple `event`
    /// frames, each strictly below the limit, with `more: true` on all but the
    /// final frame.
    #[test]
    fn large_fleet_splits_across_bounded_event_frames() {
        let agents: Vec<Value> = (0..30)
            .map(|i| json!({ "agent": format!("{i:032x}"), "name": format!("agent-{i}") }))
            .collect();
        let folders: Vec<Value> = (0..10)
            .map(|i| json!({ "path": format!("/repo/{i}"), "name": format!("repo-{i}") }))
            .collect();
        let frames = fleet_event_frames(4, true, "11", agents.clone(), folders.clone(), 600);
        assert!(
            frames.len() > 2,
            "expected multiple frames: {}",
            frames.len()
        );
        let mut joined_agents = Vec::new();
        let mut joined_folders = Vec::new();
        for (idx, frame) in frames.iter().enumerate() {
            let size = serde_json::to_vec(frame).unwrap().len();
            assert!(size <= 600, "frame {idx} exceeded budget: {size} bytes");
            let is_last = idx + 1 == frames.len();
            assert_eq!(frame["event"].get("more").is_some(), !is_last);
            joined_agents.extend(frame["event"]["agents"].as_array().unwrap().iter().cloned());
            joined_folders.extend(
                frame["event"]["folders"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .cloned(),
            );
        }
        assert_eq!(joined_agents, agents);
        assert_eq!(joined_folders, folders);
    }
}
