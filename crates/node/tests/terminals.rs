//! Terminals through the daemon: a person follows, creates, opens, types
//! into, captures and ends the shells of a folder, here and from a paired
//! host; the terminal outlives the daemon; standalone terminals work without
//! an agent; monorepo subdirectories stay separate; deleting the last agent
//! in a folder ends its terminals; agents are refused.

use std::sync::Arc;

use node::harness::{Calling, Served, served_as};
use node::{Daemon, ProfileRuntime};
use support::synthetic::*;
use support::*;
use tokio::sync::mpsc;
use tonic::Code;
use wire::{
    AttachTerminalRequest, AttachTerminalResponse, CaptureTerminalRequest, CloseTerminalRequest,
    CreateTerminalRequest, EndTerminalRequest, FollowTerminalsRequest, FollowTerminalsResponse,
    RenameTerminalRequest, TerminalAppearance, TerminalClosed, TerminalFrame, TerminalInput,
    TerminalOpen, TerminalRowRange, TerminalSize, TerminalState, attach_terminal_request,
    attach_terminal_response, capture_terminal_request, terminal_input, terminal_service_client,
};

use crate::support;

const SEGMENTS: u64 = 1 << 20;

/// A daemon able to start terminals.
fn launch() -> node::Launch {
    let mut launch = quiet_launch();
    launch.install_path = support::amux_binary();
    launch
}

/// A synthetic agent working in `folder`.
fn agent_in(install: &Install, name: &str, folder: &std::path::Path) -> SyntheticAgent {
    std::fs::create_dir_all(folder).unwrap();
    let agent = SyntheticAgent::new(install, name, SEGMENTS);
    agent.register(install);
    let mut row = agent.row(install);
    row.folder = os::fs::canonical(folder)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    install.store().put_agent(&row).unwrap();
    agent
}

fn folder_str(path: &std::path::Path) -> String {
    os::fs::canonical(path)
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

type Client = wire::terminal_service_client::TerminalServiceClient<node::harness::InMemory>;

fn person(runtime: &Arc<ProfileRuntime>, surface: analytics::Client) -> Client {
    terminal_service_client(served_as(
        runtime,
        Served::Profile,
        Calling::PersonHere(surface),
    ))
}

/// One open view, through the daemon's AttachTerminal.
struct View {
    tx: mpsc::Sender<AttachTerminalRequest>,
    rx: tonic::Streaming<AttachTerminalResponse>,
    screen: Vec<String>,
    last: Option<TerminalFrame>,
    first_full: Option<bool>,
}

impl View {
    async fn open<T>(
        client: &mut wire::terminal_service_client::TerminalServiceClient<T>,
        folder: &str,
        agent: Option<&[u8]>,
        terminal: &[u8],
        size: (u32, u32),
        device: &str,
    ) -> View
    where
        T: tonic::client::GrpcService<tonic::body::Body>,
        T::Error: Into<tonic::codegen::StdError>,
        T::ResponseBody: tonic::codegen::Body<Data = tonic::codegen::Bytes> + Send + 'static,
        <T::ResponseBody as tonic::codegen::Body>::Error: Into<tonic::codegen::StdError> + Send,
    {
        let (tx, rx) = mpsc::channel(64);
        tx.send(AttachTerminalRequest {
            of: Some(attach_terminal_request::Of::Open(TerminalOpen {
                folder: folder.to_owned(),
                agent_id: agent.map(|id| id.to_vec()),
                terminal_id: terminal.to_vec(),
                size: Some(TerminalSize {
                    cols: size.0,
                    rows: size.1,
                }),
                appearance: TerminalAppearance::Dark as i32,
                device: device.into(),
                again: false,
            })),
        })
        .await
        .unwrap();
        let outbound =
            futures_util::stream::unfold(
                rx,
                |mut rx| async move { rx.recv().await.map(|m| (m, rx)) },
            );
        let rx = client
            .attach_terminal(outbound)
            .await
            .expect("the attach")
            .into_inner();
        View {
            tx,
            rx,
            screen: Vec::new(),
            last: None,
            first_full: None,
        }
    }

    async fn send(&self, of: attach_terminal_request::Of) {
        self.tx
            .send(AttachTerminalRequest { of: Some(of) })
            .await
            .unwrap();
    }

    async fn type_text(&self, text: &str) {
        self.send(attach_terminal_request::Of::Input(TerminalInput {
            of: Some(terminal_input::Of::Text(text.into())),
        }))
        .await;
    }

    /// Takes frames, acking each, until `done` holds of the screen.
    async fn until(&mut self, what: &str, done: impl Fn(&View) -> bool) {
        let waited = tokio::time::timeout(PATIENCE, async {
            while !(self.last.is_some() && done(self)) {
                let message = self
                    .rx
                    .message()
                    .await
                    .expect("the stream")
                    .expect("a message");
                if let Some(attach_terminal_response::Of::Frame(frame)) = message.of {
                    self.first_full.get_or_insert(frame.full);
                    let rows = frame.size.map_or(0, |s| s.rows as usize);
                    if frame.full || self.screen.len() != rows {
                        self.screen = vec![String::new(); rows];
                    }
                    for row in &frame.rows {
                        if let Some(line) = self.screen.get_mut(row.y as usize) {
                            *line = row
                                .runs
                                .iter()
                                .map(|r| r.text.as_str())
                                .collect::<String>()
                                .trim_end()
                                .to_owned();
                        }
                    }
                    self.send(attach_terminal_request::Of::Ack(frame.number))
                        .await;
                    self.last = Some(frame);
                }
            }
        })
        .await;
        assert!(
            waited.is_ok(),
            "waited for {what}; the screen:\n{}",
            self.screen.join("\n")
        );
    }

    fn shows(&self, line: &str) -> bool {
        self.screen.iter().any(|l| l.trim() == line)
    }
}

async fn next_list(
    stream: &mut tonic::Streaming<FollowTerminalsResponse>,
    done: impl Fn(&FollowTerminalsResponse) -> bool,
) -> FollowTerminalsResponse {
    tokio::time::timeout(PATIENCE, async {
        loop {
            let list = stream.message().await.unwrap().expect("the list");
            if done(&list) {
                return list;
            }
        }
    })
    .await
    .expect("the list to change")
}

/// Ends every terminal process under a profile when dropped: terminals
/// outlive their daemon on purpose, so a test that ends early would leave
/// its shells running.
struct Reaper(std::path::PathBuf);

impl Drop for Reaper {
    fn drop(&mut self) {
        let Ok(entries) = std::fs::read_dir(self.0.join("terminals")) else {
            return;
        };
        for entry in entries.flatten() {
            let pid = std::fs::read_to_string(entry.path().join("lock"))
                .ok()
                .and_then(|text| text.trim().parse().ok());
            if let Some(process) = pid.and_then(|pid| os::process::ProcessRef::open(pid).ok()) {
                let _ = process.kill_tree();
            }
        }
    }
}

// The reaper goes first: fields drop in order, and the install's drop
// removes the folders it reads.
struct Host {
    _reaper: Reaper,
    install: Install,
    daemon: Option<Daemon>,
    runtime: Arc<ProfileRuntime>,
}

impl Host {
    async fn start(install: Install, launch: node::Launch) -> Host {
        let reaper = Reaper(install.profile_dir());
        let daemon = install.start("boot-1", launch).await;
        let runtime = runtime(&daemon, &install);
        Host {
            install,
            daemon: Some(daemon),
            runtime,
            _reaper: reaper,
        }
    }

    async fn stop(&mut self) {
        self.daemon.take().unwrap().shutdown().await.unwrap();
    }
}

/// Follow, create, open, type and read back; the list shows the terminal
/// and its state; ending it takes it off the list.
#[tokio::test]
async fn a_person_runs_a_command_in_a_workspace_terminal() {
    let install = Install::new();
    let agent = agent_in(&install, "coder", &install.path("code"));
    let code = folder_str(&install.path("code"));
    let host = Host::start(install, launch()).await;
    let mut client = person(&host.runtime, analytics::Client::Mac);
    let mut follow = client
        .follow_terminals(FollowTerminalsRequest {
            folder: code.clone(),
        })
        .await
        .unwrap()
        .into_inner();
    next_list(&mut follow, |list| list.terminals.is_empty()).await;
    let created = client
        .create_terminal(CreateTerminalRequest {
            folder: code.clone(),
            agent_id: Some(agent.id.as_bytes().to_vec()),
            size: Some(TerminalSize { cols: 80, rows: 24 }),
        })
        .await
        .unwrap()
        .into_inner()
        .terminal
        .unwrap();
    assert!(!created.id.is_empty());
    assert_eq!(created.cwd, code);
    next_list(&mut follow, |list| {
        list.terminals.iter().any(|t| t.id == created.id)
    })
    .await;
    let mut view = View::open(
        &mut client,
        &code,
        Some(agent.id.as_bytes()),
        &created.id,
        (80, 24),
        "",
    )
    .await;
    view.type_text("echo h''i\r").await;
    view.until("echo's output", |v| v.shows("hi")).await;
    assert_eq!(view.last.as_ref().unwrap().view.as_ref().unwrap().views, 1);
    // The list shows what was said last, not the prompt below it.
    next_list(&mut follow, |list| {
        list.terminals.iter().any(|t| t.last_line.trim() == "hi")
    })
    .await;
    // Renamed, the list says so.
    let renamed = client
        .rename_terminal(RenameTerminalRequest {
            folder: code.clone(),
            terminal_id: created.id.clone(),
            name: "server".into(),
        })
        .await
        .unwrap()
        .into_inner()
        .terminal
        .unwrap();
    assert_eq!(renamed.name, "server");
    next_list(&mut follow, |list| {
        list.terminals.iter().any(|t| t.name == "server" && t.named)
    })
    .await;
    let ended = client
        .end_terminal(EndTerminalRequest {
            folder: code.clone(),
            terminal_id: created.id.clone(),
        })
        .await
        .unwrap()
        .into_inner();
    assert!(ended.ended);
    next_list(&mut follow, |list| list.terminals.is_empty()).await;
    until("the terminal's folder to go", || async {
        let left = std::fs::read_dir(host.install.profile_dir().join("terminals"))
            .map(|d| d.count())
            .unwrap_or(0);
        if left == 0 {
            Ok(())
        } else {
            Err(format!("{left} left"))
        }
    })
    .await
    .unwrap();
}

/// Every caller naming a folder sees its terminals; a different folder sees
/// none, and cannot name them. Subdirectories of a git repo stay separate.
#[tokio::test]
async fn terminals_belong_to_a_folder() {
    let install = Install::new();
    let mono = install.path("mono");
    std::fs::create_dir_all(mono.join(".git")).unwrap();
    let app_dir = mono.join("app");
    let web_dir = mono.join("web");
    let coder = agent_in(&install, "coder", &app_dir);
    let _other = agent_in(&install, "other", &web_dir);
    let app = folder_str(&app_dir);
    let web = folder_str(&web_dir);
    let host = Host::start(install, launch()).await;
    let mut client = person(&host.runtime, analytics::Client::Mac);
    let created = client
        .create_terminal(CreateTerminalRequest {
            folder: app.clone(),
            agent_id: Some(coder.id.as_bytes().to_vec()),
            size: None,
        })
        .await
        .unwrap()
        .into_inner()
        .terminal
        .unwrap();
    let list = |folder: &str| {
        let mut client = client.clone();
        let folder = folder.to_owned();
        async move {
            let mut follow = client
                .follow_terminals(FollowTerminalsRequest { folder })
                .await
                .unwrap()
                .into_inner();
            follow.message().await.unwrap().unwrap()
        }
    };
    assert_eq!(list(&app).await.terminals.len(), 1);
    assert!(
        list(&web).await.terminals.is_empty(),
        "sibling subdirectory in the same repo keeps its own terminal list"
    );
    let refused = client
        .end_terminal(EndTerminalRequest {
            folder: web.clone(),
            terminal_id: created.id.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code(), Code::NotFound);
    client
        .end_terminal(EndTerminalRequest {
            folder: app,
            terminal_id: created.id,
        })
        .await
        .unwrap();
}

/// Standalone device-level terminals work with no agent: an empty folder
/// addresses the host's home directory, and any existing folder on disk
/// works directly.
#[tokio::test]
async fn standalone_device_terminals_work_without_an_agent() {
    let install = Install::new();
    std::fs::create_dir_all(install.path("home")).unwrap();
    let host = Host::start(install, launch()).await;
    let mut client = person(&host.runtime, analytics::Client::Mac);
    let mut follow = client
        .follow_terminals(FollowTerminalsRequest {
            folder: String::new(),
        })
        .await
        .unwrap()
        .into_inner();
    next_list(&mut follow, |list| list.terminals.is_empty()).await;
    let created = client
        .create_terminal(CreateTerminalRequest {
            folder: String::new(),
            agent_id: None,
            size: Some(TerminalSize { cols: 80, rows: 24 }),
        })
        .await
        .unwrap()
        .into_inner()
        .terminal
        .unwrap();
    let home = os::fs::canonical(&host.install.path("home")).unwrap();
    assert_eq!(created.cwd, home.to_string_lossy());
    next_list(&mut follow, |list| {
        list.terminals.iter().any(|t| t.id == created.id)
    })
    .await;
    let mut view = View::open(&mut client, "", None, &created.id, (80, 24), "").await;
    view.type_text("echo st''andalone\r").await;
    view.until("echo's output", |v| v.shows("standalone")).await;
    drop(view);
    let ended = client
        .end_terminal(EndTerminalRequest {
            folder: String::new(),
            terminal_id: created.id,
        })
        .await
        .unwrap()
        .into_inner();
    assert!(ended.ended);
    next_list(&mut follow, |list| list.terminals.is_empty()).await;
}

/// Deleting the last agent in a plain folder ends that folder's terminals
/// without touching standalone terminals in another folder.
#[tokio::test(flavor = "multi_thread")]
async fn deleting_the_last_agent_in_a_plain_folder_ends_its_terminals() {
    let install = Install::new();
    let code_dir = install.path("code");
    let scratch_dir = install.path("scratch");
    std::fs::create_dir_all(&scratch_dir).unwrap();
    let agent = agent_in(&install, "coder", &code_dir);
    let code = folder_str(&code_dir);
    let scratch = folder_str(&scratch_dir);
    let mut host = Host::start(install, launch()).await;
    let mut client = person(&host.runtime, analytics::Client::Mac);
    let mut code_follow = client
        .follow_terminals(FollowTerminalsRequest {
            folder: code.clone(),
        })
        .await
        .unwrap()
        .into_inner();
    let code_term = client
        .create_terminal(CreateTerminalRequest {
            folder: code.clone(),
            agent_id: Some(agent.id.as_bytes().to_vec()),
            size: None,
        })
        .await
        .unwrap()
        .into_inner()
        .terminal
        .unwrap();
    let scratch_term = client
        .create_terminal(CreateTerminalRequest {
            folder: scratch.clone(),
            agent_id: None,
            size: None,
        })
        .await
        .unwrap()
        .into_inner()
        .terminal
        .unwrap();
    next_list(&mut code_follow, |list| {
        list.terminals.iter().any(|t| t.id == code_term.id)
    })
    .await;

    host.runtime.delete(agent.id).await.unwrap();
    next_list(&mut code_follow, |list| list.terminals.is_empty()).await;

    let mut scratch_follow = client
        .follow_terminals(FollowTerminalsRequest {
            folder: scratch.clone(),
        })
        .await
        .unwrap()
        .into_inner();
    next_list(&mut scratch_follow, |list| {
        list.terminals.iter().any(|t| t.id == scratch_term.id)
    })
    .await;
    client
        .end_terminal(EndTerminalRequest {
            folder: scratch,
            terminal_id: scratch_term.id,
        })
        .await
        .unwrap();
    drop(code_follow);
    drop(scratch_follow);
    drop(client);
    host.stop().await;
}

/// Agents do not drive terminals: refused on the profile's entry, and the
/// service is not on an agent's tools socket at all.
#[tokio::test]
async fn an_agent_is_refused() {
    let install = Install::new();
    let agent = agent_in(&install, "coder", &install.path("code"));
    let code = folder_str(&install.path("code"));
    let host = Host::start(install, launch()).await;
    let calling = Calling::Agent {
        host: host.runtime.host(),
        agent: agent.id,
        name: "coder".into(),
        incarnation: 1,
        provider: "claude".into(),
        permission: None,
    };
    let mut as_agent =
        terminal_service_client(served_as(&host.runtime, Served::Profile, calling.clone()));
    let refused = as_agent
        .create_terminal(CreateTerminalRequest {
            folder: code.clone(),
            agent_id: Some(agent.id.as_bytes().to_vec()),
            size: None,
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code(), Code::PermissionDenied, "{refused:?}");
    let mut tools =
        terminal_service_client(served_as(&host.runtime, Served::Tools(agent.id), calling));
    let unserved = tools
        .create_terminal(CreateTerminalRequest {
            folder: code,
            agent_id: Some(agent.id.as_bytes().to_vec()),
            size: None,
        })
        .await
        .unwrap_err();
    assert_eq!(unserved.code(), Code::Unimplemented);
}

/// A view that drops and comes back gets the whole screen in its first
/// frame; two views share one terminal, sized for the one on top.
#[tokio::test]
async fn views_come_and_go() {
    let install = Install::new();
    let agent = agent_in(&install, "coder", &install.path("code"));
    let code = folder_str(&install.path("code"));
    let host = Host::start(install, launch()).await;
    let mut mac = person(&host.runtime, analytics::Client::Mac);
    let id = mac
        .create_terminal(CreateTerminalRequest {
            folder: code.clone(),
            agent_id: Some(agent.id.as_bytes().to_vec()),
            size: None,
        })
        .await
        .unwrap()
        .into_inner()
        .terminal
        .unwrap()
        .id;
    let mut view = View::open(
        &mut mac,
        &code,
        Some(agent.id.as_bytes()),
        &id,
        (80, 24),
        "",
    )
    .await;
    view.type_text("echo h''i\r").await;
    view.until("echo", |v| v.shows("hi")).await;
    drop(view);
    let mut again = View::open(
        &mut mac,
        &code,
        Some(agent.id.as_bytes()),
        &id,
        (80, 24),
        "",
    )
    .await;
    again.until("the screen", |v| v.shows("hi")).await;
    assert_eq!(again.first_full, Some(true));
    // A phone opens it: the terminal takes the phone's size, and the Mac's
    // view says whose size it shows. The client's name is the daemon's
    // when the client gives none.
    let mut phone_client = person(&host.runtime, analytics::Client::Ios);
    let mut phone = View::open(
        &mut phone_client,
        &code,
        Some(agent.id.as_bytes()),
        &id,
        (40, 30),
        "",
    )
    .await;
    phone
        .until("the phone's size", |v| {
            v.last.as_ref().unwrap().size == Some(TerminalSize { cols: 40, rows: 30 })
        })
        .await;
    again
        .until("the Mac to see the phone's size", |v| {
            let frame = v.last.as_ref().unwrap();
            let view = frame.view.clone().unwrap_or_default();
            frame.size == Some(TerminalSize { cols: 40, rows: 30 })
                && view.sized_for == "iPhone"
                && view.views == 2
        })
        .await;
    drop(phone);
    again
        .until("the Mac's size back", |v| {
            v.last.as_ref().unwrap().size == Some(TerminalSize { cols: 80, rows: 24 })
        })
        .await;
}

/// A terminal closed with no view of one's own lives on while anyone views
/// it, ends once nobody does, and is then gone, which is an answer too.
#[tokio::test]
async fn closing_ends_a_terminal_nobody_uses() {
    let install = Install::new();
    let agent = agent_in(&install, "coder", &install.path("code"));
    let code = folder_str(&install.path("code"));
    let host = Host::start(install, launch()).await;
    let mut client = person(&host.runtime, analytics::Client::Mac);
    let mut follow = client
        .follow_terminals(FollowTerminalsRequest {
            folder: code.clone(),
        })
        .await
        .unwrap()
        .into_inner();
    let id = client
        .create_terminal(CreateTerminalRequest {
            folder: code.clone(),
            agent_id: Some(agent.id.as_bytes().to_vec()),
            size: None,
        })
        .await
        .unwrap()
        .into_inner()
        .terminal
        .unwrap()
        .id;
    let close = CloseTerminalRequest {
        folder: code.clone(),
        terminal_id: id.clone(),
    };
    let mut view = View::open(
        &mut client,
        &code,
        Some(agent.id.as_bytes()),
        &id,
        (80, 24),
        "",
    )
    .await;
    view.until("the prompt", |v| {
        v.last.as_ref().unwrap().summary.as_ref().unwrap().state() == TerminalState::Prompt
    })
    .await;
    next_list(&mut follow, |list| {
        list.terminals.iter().any(|t| t.views == 1)
    })
    .await;
    let answer = client.close_terminal(close.clone()).await.unwrap();
    assert_eq!(answer.into_inner().closed(), TerminalClosed::Kept);
    drop(view);
    next_list(&mut follow, |list| {
        list.terminals
            .iter()
            .any(|t| t.views == 0 && t.state() == TerminalState::Prompt)
    })
    .await;
    let answer = client.close_terminal(close.clone()).await.unwrap();
    assert_eq!(answer.into_inner().closed(), TerminalClosed::Ended);
    next_list(&mut follow, |list| list.terminals.is_empty()).await;
    let answer = client.close_terminal(close).await.unwrap();
    assert_eq!(answer.into_inner().closed(), TerminalClosed::Gone);
}

/// A capture is an attachment: short output as text, long output as a
/// file the agent's host serves, each with `terminal_capture`.
#[tokio::test]
async fn a_capture_is_an_attachment() {
    let install = Install::new();
    let agent = agent_in(&install, "coder", &install.path("code"));
    let code = folder_str(&install.path("code"));
    let host = Host::start(install, launch()).await;
    let mut client = person(&host.runtime, analytics::Client::Mac);
    let id = client
        .create_terminal(CreateTerminalRequest {
            folder: code.clone(),
            agent_id: Some(agent.id.as_bytes().to_vec()),
            size: Some(TerminalSize {
                cols: 100,
                rows: 40,
            }),
        })
        .await
        .unwrap()
        .into_inner()
        .terminal
        .unwrap()
        .id;
    let mut view = View::open(
        &mut client,
        &code,
        Some(agent.id.as_bytes()),
        &id,
        (100, 40),
        "",
    )
    .await;
    view.type_text("echo sh''ort\r").await;
    view.until("echo", |v| v.shows("short")).await;
    let capture = |rows: Option<(u64, u64)>| {
        let mut client = client.clone();
        let request = CaptureTerminalRequest {
            folder: code.clone(),
            agent_id: agent.id.as_bytes().to_vec(),
            terminal_id: id.clone(),
            what: Some(match rows {
                None => capture_terminal_request::What::Screen(wire::CaptureScreen {}),
                Some((first, last)) => {
                    capture_terminal_request::What::Rows(TerminalRowRange { first, last })
                }
            }),
        };
        async move {
            client
                .capture_terminal(request)
                .await
                .unwrap()
                .into_inner()
                .attachment
                .unwrap()
        }
    };
    let short = capture(None).await;
    let Some(wire::attachment::Of::Text(text)) = &short.of else {
        panic!("short output is text: {short:?}")
    };
    assert!(
        text.text.lines().any(|l| l.trim() == "short"),
        "{}",
        text.text
    );
    assert!(short.terminal_capture.is_some());
    // 120 rows of 100 digits, over the 8 KB a text attachment holds, make
    // a file.
    let rows: String = (1..=120).map(|row| format!("{row:0100}\n")).collect();
    std::fs::write(host.install.path("code").join("rows.txt"), rows).unwrap();
    view.type_text("cat rows.txt\r").await;
    view.until("the rows", |v| v.screen.iter().any(|l| l.ends_with("120")))
        .await;
    let scrollback = view.last.as_ref().unwrap().scrollback;
    let long = capture(Some((0, scrollback + 39))).await;
    let Some(wire::attachment::Of::File(blob)) = &long.of else {
        panic!("long output is a file: {long:?}")
    };
    assert_eq!(blob.mime, "text/plain");
    let bytes = host
        .runtime
        .get_blob(wire::GetBlobRequest {
            agent_id: agent.id.as_bytes().to_vec(),
            hash: blob.hash.clone(),
        })
        .await
        .unwrap()
        .bytes;
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains(&format!("{:0100}", 120)), "{text}");
}

/// Oldest first, whatever their ids, and the same after a restart finds
/// them again: a list that shuffled would move rows under a finger.
#[tokio::test]
async fn a_workspaces_terminals_are_listed_in_the_order_they_were_made() {
    let install = Install::new();
    let agent = agent_in(&install, "coder", &install.path("code"));
    let code = folder_str(&install.path("code"));
    let mut host = Host::start(install, launch()).await;
    let mut client = person(&host.runtime, analytics::Client::Mac);
    let mut made = Vec::new();
    for _ in 0..4 {
        let created = client
            .create_terminal(CreateTerminalRequest {
                folder: code.clone(),
                agent_id: Some(agent.id.as_bytes().to_vec()),
                size: Some(TerminalSize { cols: 80, rows: 24 }),
            })
            .await
            .unwrap()
            .into_inner()
            .terminal
            .unwrap();
        made.push(created.id);
    }
    let follow = FollowTerminalsRequest { folder: code };
    for boot in ["boot-1", "boot-2"] {
        if boot != "boot-1" {
            drop(client);
            host.stop().await;
            let daemon = host.install.start(boot, launch()).await;
            host.runtime = runtime(&daemon, &host.install);
            host.daemon = Some(daemon);
            client = person(&host.runtime, analytics::Client::Mac);
        }
        let mut lists = client
            .follow_terminals(follow.clone())
            .await
            .unwrap()
            .into_inner();
        let listed = next_list(&mut lists, |list| list.terminals.len() == 4).await;
        let listed: Vec<_> = listed.terminals.into_iter().map(|t| t.id).collect();
        assert_eq!(listed, made, "{boot}");
    }
    host.stop().await;
}

/// The terminal outlives its daemon: the next daemon dials it, and a view
/// gets the screen as it was.
#[tokio::test]
async fn a_terminal_outlives_a_daemon_restart() {
    let install = Install::new();
    let agent = agent_in(&install, "coder", &install.path("code"));
    let code = folder_str(&install.path("code"));
    let mut host = Host::start(install, launch()).await;
    let mut client = person(&host.runtime, analytics::Client::Mac);
    let id = client
        .create_terminal(CreateTerminalRequest {
            folder: code.clone(),
            agent_id: Some(agent.id.as_bytes().to_vec()),
            size: None,
        })
        .await
        .unwrap()
        .into_inner()
        .terminal
        .unwrap()
        .id;
    let mut view = View::open(
        &mut client,
        &code,
        Some(agent.id.as_bytes()),
        &id,
        (80, 24),
        "",
    )
    .await;
    view.type_text("echo be''fore\r").await;
    view.until("echo", |v| v.shows("before")).await;
    drop(view);
    drop(client);
    host.stop().await;
    let Host {
        _reaper: reaper,
        install,
        ..
    } = host;
    let daemon = install.start("boot-2", launch()).await;
    let runtime = runtime(&daemon, &install);
    let mut client = person(&runtime, analytics::Client::Mac);
    let mut follow = client
        .follow_terminals(FollowTerminalsRequest {
            folder: code.clone(),
        })
        .await
        .unwrap()
        .into_inner();
    next_list(&mut follow, |list| {
        list.terminals.iter().any(|t| t.id == id)
    })
    .await;
    let mut view = View::open(
        &mut client,
        &code,
        Some(agent.id.as_bytes()),
        &id,
        (80, 24),
        "",
    )
    .await;
    view.until("the screen from before", |v| v.shows("before"))
        .await;
    client
        .end_terminal(EndTerminalRequest {
            folder: code,
            terminal_id: id,
        })
        .await
        .unwrap();
    daemon.shutdown().await.unwrap();
    drop(reaper);
    drop(install);
}

/// What runs in a terminal ends with the terminal's process, even one that
/// was killed and could end nothing itself.
#[tokio::test]
async fn what_a_terminal_runs_ends_with_its_process() {
    let install = Install::new();
    let code = install.path("code");
    std::fs::create_dir_all(&code).unwrap();
    let code = folder_str(&code);
    let host = Host::start(install, launch()).await;
    let mut client = person(&host.runtime, analytics::Client::Mac);
    let created = client
        .create_terminal(CreateTerminalRequest {
            folder: code.clone(),
            agent_id: None,
            size: None,
        })
        .await
        .unwrap()
        .into_inner();
    let id = created.terminal.unwrap().id;
    let mut view = View::open(&mut client, &code, None, &id, (80, 24), "").await;
    view.type_text(match cfg!(windows) {
        true => "powershell -NoProfile -Command 'echo \"pid-$PID\"; sleep 100'\r",
        false => "sh -c 'echo pid-$$; exec sleep 100'\r",
    })
    .await;
    let pid = |view: &View| -> Option<u32> {
        let mut lines = view.screen.iter();
        lines.find_map(|line| line.trim().strip_prefix("pid-")?.parse().ok())
    };
    view.until("its process", |v| pid(v).is_some()).await;
    let run = os::process::ProcessRef::open(pid(&view).unwrap()).unwrap();

    let terminals = host.install.profile_dir().join("terminals");
    let dir = std::fs::read_dir(terminals).unwrap().next().unwrap();
    let lock = std::fs::read_to_string(dir.unwrap().path().join("lock")).unwrap();
    let terminal = os::process::ProcessRef::open(lock.trim().parse().unwrap()).unwrap();
    terminal.kill().unwrap();
    until("what it ran to end", || async {
        match run.alive() {
            true => Err("it still runs".to_owned()),
            false => Ok(()),
        }
    })
    .await
    .unwrap();
}

/// A person on a paired laptop opens a terminal on the desk's workspace:
/// the laptop's node carries every call, the attach stream among them, to
/// the desk unread.
#[tokio::test]
async fn a_terminal_opens_from_a_paired_host() {
    let desk = Install::new();
    let agent = agent_in(&desk, "coder", &desk.path("code"));
    let code = folder_str(&desk.path("code"));
    let reaper = Reaper(desk.profile_dir());
    let desk_daemon = node::start(desk.serving("boot-1", launch()), None)
        .await
        .unwrap();
    let desk_runtime = runtime(&desk_daemon, &desk);
    let laptop = Install::new();
    let laptop_daemon = node::start(laptop.serving("boot-1", quiet_launch()), None)
        .await
        .unwrap();
    let laptop_runtime = runtime(&laptop_daemon, &laptop);
    let (desk_edge, laptop_edge) = (desk_runtime.edge().unwrap(), laptop_runtime.edge().unwrap());
    desk_edge.trust(&laptop_edge).await.unwrap();
    laptop_edge.trust(&desk_edge).await.unwrap();
    let _link = laptop_edge.link_in_process(&desk_edge).unwrap();
    assert!(wait_for_route(&laptop_edge, desk_runtime.host(), PATIENCE).await);
    let channel = addressed(&laptop_runtime, &wire::authority(&desk_runtime.host())).await;
    let mut client = terminal_service_client(channel);
    let created = client
        .create_terminal(CreateTerminalRequest {
            folder: code.clone(),
            agent_id: Some(agent.id.as_bytes().to_vec()),
            size: None,
        })
        .await
        .unwrap()
        .into_inner()
        .terminal
        .unwrap();
    let mut view = View::open(
        &mut client,
        &code,
        Some(agent.id.as_bytes()),
        &created.id,
        (90, 30),
        "Laptop",
    )
    .await;
    view.type_text("echo fr''om-afar\r").await;
    view.until("echo, through the link", |v| v.shows("from-afar"))
        .await;
    assert_eq!(
        view.last.as_ref().unwrap().size,
        Some(TerminalSize { cols: 90, rows: 30 })
    );
    drop(view);
    client
        .end_terminal(EndTerminalRequest {
            folder: code,
            terminal_id: created.id,
        })
        .await
        .unwrap();
    drop(client);
    laptop_daemon.shutdown().await.unwrap();
    desk_daemon.shutdown().await.unwrap();
    drop(reaper);
}

/// Records every push the daemon sends.
#[derive(Default)]
struct Pushes(std::sync::Mutex<Vec<node::Push>>);

impl node::PushSender for Pushes {
    fn send<'a>(
        &'a self,
        push: &'a node::Push,
        cloud: Option<node::PushCloud>,
    ) -> node::PushFuture<'a> {
        self.0.lock().unwrap().push(push.clone());
        node::NoopSender.send(push, cloud)
    }
}

impl Pushes {
    fn sent(&self) -> Vec<node::Push> {
        self.0.lock().unwrap().clone()
    }
}

/// Runs `command` in a fresh view, leaves the view once the command runs
/// (or, `watched`, once it has ended), and gives the push a moment.
async fn run_and_leave(
    client: &mut Client,
    folder: &str,
    agent: Option<&[u8]>,
    terminal: &[u8],
    command: &str,
    watched: bool,
) {
    let mut view = View::open(client, folder, agent, terminal, (80, 24), "Mac").await;
    let at_prompt = |view: &View| {
        view.last
            .as_ref()
            .and_then(|frame| frame.summary.as_ref())
            .is_some_and(|summary| summary.state == TerminalState::Prompt as i32)
    };
    view.until("the prompt", at_prompt).await;
    view.type_text(&format!("{command}\r")).await;
    view.until("the command running", |view| {
        view.last
            .as_ref()
            .and_then(|frame| frame.summary.as_ref())
            .is_some_and(|summary| summary.state == TerminalState::Running as i32)
    })
    .await;
    if watched {
        view.until("the command's end", at_prompt).await;
    }
    drop(view);
}

/// A command that ran past the threshold and ended with nobody watching is
/// pushed once, naming its terminal, command, status and duration and the
/// agent the terminal was opened from; a short one, or one watched as it
/// ended, is not pushed.
#[tokio::test]
async fn a_long_command_nobody_watched_is_pushed() {
    const PHONE: [u8; 16] = [8; 16];
    let install = Install::new();
    install
        .store()
        .put_trusted_host(&store::TrustedHost {
            host_id: PHONE.to_vec(),
            pubkey: vec![7; 1952],
            name: "phone".to_owned(),
            on_account: false,
            signed_in: None,
            platform: 0,
            ssh: None,
            direct: "[]".to_owned(),
            listed: "[]".to_owned(),
            push_key: Some(vec![9; 32]),
            paired_at_ms: 0,
            last_seen_ms: None,
            introduced_by: None,
            seen: true,
            role: 0,
            started_for: None,
        })
        .unwrap();
    let agent = agent_in(&install, "builder", &install.path("code"));
    let code = folder_str(&install.path("code"));
    let pushes = Arc::new(Pushes::default());
    let mut launch = launch();
    launch.terminal_push_after_ms = 2_000;
    let options = node::StartOptions {
        push: pushes.clone(),
        ..install.options("boot-1", launch)
    };
    let _reaper = Reaper(install.profile_dir());
    let daemon = node::start(options, None).await.expect("the daemon starts");
    let runtime = runtime(&daemon, &install);
    let mut client = person(&runtime, analytics::Client::Ios);
    let agent_id = agent.id.as_bytes().to_vec();
    let terminal = client
        .create_terminal(CreateTerminalRequest {
            folder: code.clone(),
            agent_id: Some(agent_id.clone()),
            size: Some(TerminalSize { cols: 80, rows: 24 }),
        })
        .await
        .unwrap()
        .into_inner()
        .terminal
        .unwrap();

    run_and_leave(
        &mut client,
        &code,
        Some(&agent_id),
        &terminal.id,
        "sleep 3; false",
        false,
    )
    .await;
    let waited = tokio::time::timeout(PATIENCE, async {
        while pushes.sent().is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "no push came");
    let sent = pushes.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    let push = &sent[0];
    assert_eq!(push.agent_id, agent_id);
    assert_eq!(push.name, "builder");
    assert_eq!(push.recipients.len(), 1);
    assert_eq!(push.recipients[0].host_id, PHONE.to_vec());
    let node::Pushed::Said(wire::Said::TerminalFinished {
        terminal: of,
        command,
        exit_code,
        duration_ms,
    }) = &push.what
    else {
        panic!("a terminal's push: {push:?}");
    };
    assert_eq!(*of, wire::format_uuid(&terminal.id).unwrap());
    assert_eq!(command, "sleep 3; false");
    assert_eq!(*exit_code, Some(1));
    assert!((2_000..10_000).contains(duration_ms), "{duration_ms}");

    run_and_leave(
        &mut client,
        &code,
        Some(&agent_id),
        &terminal.id,
        "sleep 0.5",
        false,
    )
    .await;
    run_and_leave(
        &mut client,
        &code,
        Some(&agent_id),
        &terminal.id,
        "sleep 3",
        true,
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(
        pushes.sent().len(),
        1,
        "only the unwatched long command is pushed"
    );

    // One ended by the person did not finish.
    run_and_leave(
        &mut client,
        &code,
        Some(&agent_id),
        &terminal.id,
        "sleep 100",
        false,
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(2_500)).await;
    client
        .end_terminal(EndTerminalRequest {
            folder: code,
            terminal_id: terminal.id.clone(),
        })
        .await
        .unwrap();
    until("the terminal to end", || async {
        let left = std::fs::read_dir(install.profile_dir().join("terminals"))
            .map(|d| d.count())
            .unwrap_or(0);
        (left == 0).then_some(()).ok_or(format!("{left} left"))
    })
    .await
    .unwrap();
    assert_eq!(pushes.sent().len(), 1, "a terminal ended is not pushed");
    daemon.shutdown().await.unwrap();
}

/// Deleting a profile ends its terminals: they outlive the daemon, so one
/// left behind would run on with nothing to find it by.
#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_profiles_terminals_end() {
    use wire::installation_service_server::InstallationService as _;
    let install = Install::new();
    let agent = agent_in(&install, "coder", &install.path("code"));
    let code = folder_str(&install.path("code"));
    let _reaper = Reaper(install.profile_dir());
    let daemon = install.start("boot-1", launch()).await;
    let terminal = {
        let runtime = runtime(&daemon, &install);
        let mut client = person(&runtime, analytics::Client::Mac);
        client
            .create_terminal(CreateTerminalRequest {
                folder: code,
                agent_id: Some(agent.id.as_bytes().to_vec()),
                size: None,
            })
            .await
            .unwrap()
            .into_inner()
            .terminal
            .unwrap()
    };
    let dir_name = uuid::Uuid::from_slice(&terminal.id)
        .unwrap()
        .simple()
        .to_string();
    let dir = install
        .profile_dir()
        .join("terminals")
        .join(&dir_name[..12]);
    let pid: u32 = std::fs::read_to_string(dir.join("lock"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(os::process::ProcessRef::open(pid).is_ok());
    let door = daemon.front_door();
    door.create_profile(tonic::Request::new(wire::CreateProfileRequest {
        label: Some("spare".to_owned()),
    }))
    .await
    .unwrap();
    door.delete_profile(tonic::Request::new(wire::DeleteProfileRequest {
        profile_id: install.profile.as_bytes().to_vec(),
    }))
    .await
    .unwrap();
    assert!(
        os::process::ProcessRef::open(pid).is_err(),
        "the terminal's process is still running"
    );
    drop(door);
    daemon.shutdown().await.unwrap();
}
