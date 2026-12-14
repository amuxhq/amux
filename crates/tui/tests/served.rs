//! The terminal client against served hosts: a testnet of real daemons and
//! agent processes on the fake providers, observed through a client
//! service the way a terminal subscribes. Drafts across leaving a chat and
//! the client closing, and chats on agents a far host deleted or stopped
//! linking. The agents are Claude, which every platform hosts.

use std::time::Duration;

use net_harness::{AgentDecl, FakeKind, Net, PATIENCE, Topology};
use provider_fakes::script::Step;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use tui::{ColorMode, Theme};

fn theme() -> Theme {
    Theme::dark(ColorMode::TrueColor)
}

/// A client of `host`'s node in memory, through its router and carrier, as
/// the fleet and its chats call it.
fn node(net: &Net, host: &str) -> client::Client {
    client::Client::in_memory(net.entrance(host).unwrap(), client::Surface::Terminal)
}

/// `agent` on desk, as an act on it is addressed: to desk, by its id there.
fn desks(net: &Net, agent: &[u8]) -> wire::AgentRef {
    wire::AgentRef {
        host_id: net.host("desk").unwrap().host_id.as_bytes().to_vec(),
        agent_id: agent.to_vec(),
    }
}

/// A desk and a laptop that reach each other.
fn topology() -> Topology {
    Topology::new()
        .host("desk")
        .host("laptop")
        .link("desk", "laptop")
}

fn text(chunk: &str) -> Step {
    Step::Text {
        chunks: vec![chunk.to_owned()],
    }
}

// --- a draft across leaving the chat -----------------------------------------

/// The client's next event from a task it spawned (a chat opening), applied.
async fn next_app_event(app: &mut tui::App) {
    let event = tokio::time::timeout(PATIENCE, app.receiver.recv())
        .await
        .expect("the client's task answers")
        .expect("the client's event channel is open");
    app.event(event);
}

/// Opens `id`'s chat the way Enter on its home row does, and waits for it.
async fn open_chat(app: &mut tui::App, id: &[u8]) {
    app.config.initial_chat = Some(id.to_vec());
    app.fleet_changed();
    if !app
        .chat
        .as_ref()
        .is_some_and(|chat| chat.view.agent_id == id)
    {
        next_app_event(app).await;
    }
    assert!(
        app.chat
            .as_ref()
            .is_some_and(|chat| chat.view.agent_id == id),
        "the chat opened"
    );
}

/// docs/TERMINAL.md: the client owns the drafts, and "the composer takes a
/// draft at any time". A half-written prompt is the person's work: going
/// home with the leader then `s` and coming back to the same chat must find
/// it in the composer, as the phone keeps it (docs/IOS.md: leaving the page
/// loses none of the draft).
#[tokio::test(flavor = "multi_thread")]
async fn a_draft_left_in_a_chat_is_in_its_composer_when_the_chat_opens_again() {
    let net = Net::start(
        Topology::new().host("desk").agent(
            AgentDecl::new("worker", "desk")
                .kind(FakeKind::Claude)
                .steps(vec![text("Ready."), Step::TurnEnd])
                .prompt("go"),
        ),
    )
    .await
    .unwrap();
    net.settle("worker").await.unwrap();
    let worker = net.agent("worker").unwrap().id;
    let client = node(&net, "desk");
    let fleet = ui_runtime::Fleet::connect(client.clone(), client::SystemClock)
        .await
        .unwrap();
    let config = tui::TuiConfig {
        working_dir: "/".into(),
        leader: 'a',
        theme: theme(),
        initial_chat: None,
        version: String::new(),
        local_host: net.host("desk").unwrap().host_id.as_bytes().to_vec(),
        layout: None,
        system_clipboard: false,
        self_update: None,
    };
    let mut app = tui::App::new(client, fleet, config);
    let mut changed = app.fleet.changed();
    while app.fleet.state().find(worker.as_bytes()).is_none() {
        tokio::time::timeout(PATIENCE, changed.changed())
            .await
            .expect("the fleet lists the worker")
            .unwrap();
    }

    open_chat(&mut app, worker.as_bytes()).await;
    for c in "important unsent draft".chars() {
        app.key(crossterm::event::KeyEvent::from(
            crossterm::event::KeyCode::Char(c),
        ));
    }
    assert_eq!(
        app.chat.as_ref().unwrap().view.editor.text(),
        "important unsent draft"
    );
    // The leader, then `s`: home.
    app.key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('a'),
        crossterm::event::KeyModifiers::CONTROL,
    ));
    app.key(crossterm::event::KeyEvent::from(
        crossterm::event::KeyCode::Char('s'),
    ));
    assert!(app.chat.is_none(), "home");

    open_chat(&mut app, worker.as_bytes()).await;
    assert_eq!(
        app.chat.as_ref().unwrap().view.editor.text(),
        "important unsent draft",
        "the draft waits in the chat's composer"
    );

    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

// --- the client closing, and a chat closing under the person ----------------

/// A served net of idle Claude agents on desk, and a client of desk.
async fn desk_of(names: &[&str]) -> (Net, client::Client, tui::TuiConfig) {
    let mut topology = Topology::new().host("desk");
    for name in names {
        topology = topology.agent(
            AgentDecl::new(name, "desk")
                .kind(FakeKind::Claude)
                .steps(vec![text("Ready."), Step::TurnEnd])
                .prompt("go"),
        );
    }
    let net = Net::start(topology).await.unwrap();
    for name in names {
        net.settle(name).await.unwrap();
    }
    let config = tui::TuiConfig {
        working_dir: "/".into(),
        leader: 'a',
        theme: theme(),
        initial_chat: None,
        version: String::new(),
        local_host: net.host("desk").unwrap().host_id.as_bytes().to_vec(),
        layout: None,
        system_clipboard: false,
        self_update: None,
    };
    let node = node(&net, "desk");
    (net, node, config)
}

/// The terminal client on `node`, once its fleet lists every one of `ids`.
async fn app_listing(node: client::Client, config: tui::TuiConfig, ids: &[&[u8]]) -> tui::App {
    let fleet = ui_runtime::Fleet::connect(node.clone(), client::SystemClock)
        .await
        .unwrap();
    let app = tui::App::new(node, fleet, config);
    let mut changed = app.fleet.changed();
    while ids.iter().any(|id| app.fleet.state().find(id).is_none()) {
        tokio::time::timeout(PATIENCE, changed.changed())
            .await
            .expect("the fleet lists the agents")
            .unwrap();
    }
    app
}

fn press(app: &mut tui::App, code: crossterm::event::KeyCode) {
    app.key(crossterm::event::KeyEvent::from(code));
}

/// A draft is the person's work and outlives the client: closing the
/// terminal client (or detaching) and opening it again finds the unsent
/// words in the agent's composer. Kept on this device, never synced. They
/// were held only in the client's memory and lost.
#[tokio::test(flavor = "multi_thread")]
async fn a_draft_outlives_the_terminal_client_closing() {
    let (net, node, config) = desk_of(&["worker"]).await;
    let worker = net.agent("worker").unwrap().id;
    let mut app = app_listing(node.clone(), config.clone(), &[worker.as_bytes()]).await;
    open_chat(&mut app, worker.as_bytes()).await;
    for c in "important unsent draft".chars() {
        press(&mut app, crossterm::event::KeyCode::Char(c));
    }
    // Quitting saves the drafts before the client goes, as `run` does.
    app.keep_drafts().await;
    drop(app);

    let mut app = app_listing(node, config, &[worker.as_bytes()]).await;
    open_chat(&mut app, worker.as_bytes()).await;
    assert_eq!(
        app.chat.as_ref().unwrap().view.editor.text(),
        "important unsent draft",
        "the draft did not outlive the client"
    );
    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// The daemon's drafts as the fleet reaches them, with its saves of an
/// emptied draft waiting while `hold` is set: the clearing a person did is
/// still on its way. It notes the agent of every draft saved.
#[derive(Clone)]
struct SlowClearing {
    inner: client::Client,
    hold: std::sync::Arc<tokio::sync::watch::Sender<bool>>,
    saved: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
}

impl SlowClearing {
    fn new(inner: client::Client, held: bool) -> SlowClearing {
        SlowClearing {
            inner,
            hold: std::sync::Arc::new(tokio::sync::watch::Sender::new(held)),
            saved: Default::default(),
        }
    }

    /// A client of `net`'s desk whose drafts go through this, and every
    /// other call to the desk's node as it is.
    fn client(&self, net: &Net) -> client::Client {
        use tonic::codegen::http;
        use tower::ServiceExt as _;
        type Server = wire::draft_service_server::DraftServiceServer<SlowClearing>;
        let prefix = format!("/{}/", <Server as tonic::server::NamedService>::NAME);
        let drafts = tonic::service::Routes::new(wire::draft_service_server(self.clone()));
        let rest = net.entrance("desk").unwrap();
        let split = tower::service_fn(move |request: http::Request<tonic::body::Body>| {
            let (drafts, rest) = (drafts.clone(), rest.clone());
            let ours = request.uri().path().starts_with(&prefix);
            async move {
                if ours {
                    drafts.oneshot(request).await
                } else {
                    rest.oneshot(request).await
                }
            }
        });
        client::Client::in_memory(split, client::Surface::Terminal)
    }
}

#[tonic::async_trait]
impl wire::draft_service_server::DraftService for SlowClearing {
    async fn update_draft(
        &self,
        request: tonic::Request<wire::UpdateDraftRequest>,
    ) -> Result<tonic::Response<wire::UpdateDraftResponse>, tonic::Status> {
        let request = request.into_inner();
        self.saved.lock().unwrap().push(request.agent_id.clone());
        let draft = request.draft.unwrap_or_default();
        if draft.text.is_empty() && draft.attachments.is_empty() {
            let _ = self.hold.subscribe().wait_for(|held| !*held).await;
        }
        let kept = self
            .inner
            .drafts()
            .update(&request.agent_id, draft)
            .await
            .map_err(client::RpcError::into_status)?;
        Ok(tonic::Response::new(wire::UpdateDraftResponse {
            draft: Some(kept),
        }))
    }

    async fn get_draft(
        &self,
        request: tonic::Request<wire::GetDraftRequest>,
    ) -> Result<tonic::Response<wire::GetDraftResponse>, tonic::Status> {
        let kept = self
            .inner
            .drafts()
            .get(&request.into_inner().agent_id)
            .await
            .map_err(client::RpcError::into_status)?;
        Ok(tonic::Response::new(wire::GetDraftResponse {
            draft: Some(kept),
        }))
    }
}

/// A draft the person cleared stays cleared while the daemon's copy is
/// still being emptied: reopening the chat at once waits for the emptying
/// and finds the composer empty, not the words this machine kept before.
#[tokio::test(flavor = "multi_thread")]
async fn a_cleared_draft_stays_cleared_before_the_daemon_hears_of_it() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let (net, daemon, config) = desk_of(&["worker"]).await;
    let worker = net.agent("worker").unwrap().id;
    daemon
        .drafts()
        .update(
            worker.as_bytes(),
            wire::Draft {
                text: "kept from before".into(),
                attachments: Vec::new(),
            },
        )
        .await
        .unwrap();
    let slow = SlowClearing::new(daemon.clone(), true);
    let mut app = app_listing(slow.client(&net), config, &[worker.as_bytes()]).await;
    let home = |app: &mut tui::App| {
        app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
        press(app, KeyCode::Char('s'));
        assert!(app.chat.is_none(), "home");
    };
    open_chat(&mut app, worker.as_bytes()).await;
    assert_eq!(
        app.chat.as_ref().unwrap().view.editor.text(),
        "kept from before"
    );
    app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.chat.as_ref().unwrap().view.editor.is_empty(), "cleared");
    home(&mut app);

    // The emptying lands only once the chat is opening again.
    let release = slow.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        release.hold.send_replace(false);
    });
    open_chat(&mut app, worker.as_bytes()).await;
    assert_eq!(
        app.chat.as_ref().unwrap().view.editor.text(),
        "",
        "the cleared draft came back from the daemon's old copy"
    );
    home(&mut app);
    tokio::time::timeout(PATIENCE, app.keep_drafts())
        .await
        .expect("the quit's save lands");
    let left = daemon.drafts().get(worker.as_bytes()).await.unwrap();
    assert!(
        left.text.is_empty(),
        "the daemon still keeps {:?} after the client quit",
        left.text
    );
    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// A chat that closes because its agent was deleted keeps no draft: the
/// words in its composer went back to this machine's daemon as the chat
/// closed, and again as the client quit, for an agent that no longer
/// exists.
#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_agents_chat_keeps_no_draft() {
    use crossterm::event::KeyCode;
    let (net, daemon, config) = desk_of(&["doomed"]).await;
    let doomed = net.agent("doomed").unwrap().id;
    let recording = SlowClearing::new(daemon.clone(), false);
    let mut app = app_listing(recording.client(&net), config, &[doomed.as_bytes()]).await;
    open_chat(&mut app, doomed.as_bytes()).await;
    for c in "half a thought".chars() {
        press(&mut app, KeyCode::Char(c));
    }

    daemon
        .agent(&desks(&net, doomed.as_bytes()))
        .delete(false)
        .await
        .unwrap();
    tokio::time::timeout(PATIENCE, async {
        while app.chat.is_some() {
            app.housekeep();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the deleted agent's chat closes");
    tokio::time::timeout(PATIENCE, app.keep_drafts())
        .await
        .expect("the quit's save lands");

    assert!(
        !recording
            .saved
            .lock()
            .unwrap()
            .contains(&doomed.as_bytes().to_vec()),
        "the deleted agent's draft was saved"
    );
    let left = daemon.drafts().get(doomed.as_bytes()).await.unwrap();
    assert!(left.text.is_empty(), "the daemon keeps {:?}", left.text);
    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// When a chat closes under the person (its agent deleted elsewhere), the
/// rest of what they are typing never acts on home: "fix x" then Enter
/// opened the window to end the focused agent and confirmed it. Home holds
/// keys for the same half second an ask does; after that its keys work.
#[tokio::test(flavor = "multi_thread")]
async fn words_typed_into_a_chat_that_closes_under_the_person_end_no_other_agent() {
    use crossterm::event::KeyCode;
    let (net, client, config) = desk_of(&["doomed", "healthy"]).await;
    let doomed = net.agent("doomed").unwrap().id;
    let healthy = net.agent("healthy").unwrap().id;
    let mut app = app_listing(
        client.clone(),
        config,
        &[doomed.as_bytes(), healthy.as_bytes()],
    )
    .await;
    // Home's focus on healthy, as the person left it.
    press(&mut app, KeyCode::Char('/'));
    for c in "healthy".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Down);
    open_chat(&mut app, doomed.as_bytes()).await;

    client
        .agent(&desks(&net, doomed.as_bytes()))
        .delete(false)
        .await
        .unwrap();
    tokio::time::timeout(PATIENCE, async {
        while app.chat.is_some() {
            app.housekeep();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the deleted agent's chat closes");
    for c in "fix x".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);
    let ended = |app: &tui::App| {
        app.fleet
            .state()
            .find(healthy.as_bytes())
            .is_none_or(|agent| agent.lifecycle() != wire::Lifecycle::Live)
    };
    // A window: a key that home swallows leaves no mark to wait on.
    net_harness::holds_for(
        "the words typed as the chat closed to leave healthy running",
        Duration::from_millis(300),
        || std::future::ready(!ended(&app)),
    )
    .await
    .expect("the words typed as the chat closed ended healthy");
    let mut changed = app.fleet.changed();
    // After half a second with no key, home's keys act again.
    tokio::time::sleep(Duration::from_millis(600)).await;
    press(&mut app, KeyCode::Char('x'));
    press(&mut app, KeyCode::Enter);
    tokio::time::timeout(PATIENCE, async {
        while !ended(&app) {
            changed.changed().await.unwrap();
        }
    })
    .await
    .expect("x then Enter on home ends the focused agent");
    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// The leader then `x` in a chat settles its agent and goes home; an idle
/// agent has no work to cut short, so nothing asks first.
#[tokio::test(flavor = "multi_thread")]
async fn the_leader_then_x_settles_the_chats_agent_and_goes_home() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let (net, node, config) = desk_of(&["finished"]).await;
    let finished = net.agent("finished").unwrap().id;
    let mut app = app_listing(node, config, &[finished.as_bytes()]).await;
    open_chat(&mut app, finished.as_bytes()).await;
    let mut changed = app.fleet.changed();
    app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    press(&mut app, KeyCode::Char('x'));
    assert!(app.chat.is_none(), "home");
    tokio::time::timeout(PATIENCE, async {
        while app
            .fleet
            .state()
            .find(finished.as_bytes())
            .is_none_or(|agent| agent.filing() != wire::Filing::Closed)
        {
            changed.changed().await.unwrap();
        }
    })
    .await
    .expect("the agent is settled");
    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// The whole screen as text, one row a line.
fn screen_text(buffer: &Buffer) -> String {
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// desk's client with `name`'s chat open, `name` a Claude agent
/// on laptop, the two linked.
async fn far_chat(name: &str) -> (Net, tui::App) {
    let net = Net::start(
        topology().agent(
            AgentDecl::new(name, "laptop")
                .kind(FakeKind::Claude)
                .steps(vec![text("Ready."), Step::TurnEnd])
                .prompt("go"),
        ),
    )
    .await
    .unwrap();
    net.settle(name).await.unwrap();
    let id = net.agent(name).unwrap().id;
    let config = tui::TuiConfig {
        working_dir: "/".into(),
        leader: 'a',
        theme: theme(),
        initial_chat: None,
        version: String::new(),
        local_host: net.host("desk").unwrap().host_id.as_bytes().to_vec(),
        layout: None,
        system_clipboard: false,
        self_update: None,
    };
    let mut app = app_listing(node(&net, "desk"), config, &[id.as_bytes()]).await;
    open_chat(&mut app, id.as_bytes()).await;
    (net, app)
}

/// Every screen `app` draws for `patience`, housekeeping between.
async fn screens_for(app: &mut tui::App, patience: Duration) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    let mut screens = Vec::new();
    let until = tokio::time::Instant::now() + patience;
    while tokio::time::Instant::now() < until {
        app.housekeep();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        screens.push(screen_text(terminal.backend().buffer()));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    screens
}

/// Unlinking the agent's host is not the agent ceasing to exist: a chat
/// open on laptop's agent when desk and laptop were unlinked closed with
/// "the chat closed: no agent with that id", while laptop still ran it
/// with an approval open.
#[tokio::test(flavor = "multi_thread")]
async fn unlinking_the_agents_host_never_says_there_is_no_such_agent() {
    let (mut net, mut app) = far_chat("cx3").await;
    net.remove_link("desk", "laptop").await.unwrap();
    let screens = screens_for(&mut app, Duration::from_secs(5)).await;
    if let Some(screen) = screens
        .iter()
        .find(|screen| screen.contains("no agent with that id"))
    {
        panic!("unlinking laptop said cx3 does not exist:\n{screen}");
    }
    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// A prompt Enter cannot send because its host can't be reached never
/// leaves the composer: refused at once while the chat reads away, or
/// refused by the daemon and put back when the chat still read current.
/// Either way the words are in the composer, its top edge says the host is
/// away, nothing holds the prompt to send later, and the draft this machine
/// keeps has the words before the client quits, so a terminal closed
/// abruptly (its pane killed, no quit to save from) finds them again.
#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_for_a_host_that_cannot_be_reached_stays_in_the_composer_and_the_kept_draft() {
    use crossterm::event::KeyCode;
    let (mut net, mut app) = far_chat("far").await;
    let id = net.agent("far").unwrap().id;
    let daemon = node(&net, "desk");
    net.sever_link("desk", "laptop").unwrap();
    tokio::time::timeout(PATIENCE, async {
        loop {
            let away = app
                .chat
                .as_ref()
                .unwrap()
                .session
                .state()
                .host()
                .is_some_and(|host| host.online().is_none());
            if away {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the laptop reads away");
    for c in "race A".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    let screen = tokio::time::timeout(PATIENCE, async {
        loop {
            app.housekeep();
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let screen = screen_text(terminal.backend().buffer());
            let chat = app.chat.as_ref().unwrap();
            let underway = ui_view::prompts_underway(&chat.session.state());
            let kept = daemon.drafts().get(id.as_bytes()).await.unwrap();
            if chat.view.editor.text() == "race A"
                && underway.is_empty()
                && screen.contains("away")
                && kept.text == "race A"
            {
                return screen;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect(
        "the prompt is back in the composer and the kept draft, the edge saying the host is away",
    );
    assert!(!screen.contains("sends when"), "{screen}");
    // Closed abruptly: no quit, no drop.
    std::mem::forget(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// A chat open on an agent deleted from its own host says it was deleted
/// (or closes): it said "exited · aborted" and "Enter resumes", and Enter
/// answered "could not resume: no agent <uuid>".
#[tokio::test(flavor = "multi_thread")]
async fn a_chat_on_an_agent_deleted_on_its_far_host_never_offers_to_resume_it() {
    let (mut net, mut app) = far_chat("i1").await;
    net.delete("i1").await.unwrap();
    let screens = screens_for(&mut app, Duration::from_secs(5)).await;
    let last = screens.last().cloned().unwrap_or_default();
    assert!(
        app.chat.is_none() || last.contains("deleted"),
        "five seconds after i1 was deleted its chat neither closed nor said so:\n{last}"
    );
    if let Some(screen) = screens
        .iter()
        .find(|screen| screen.contains("Enter resumes"))
    {
        panic!("the deleted i1's chat offered to resume it:\n{screen}");
    }
    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// The terminal client on `node`, once its fleet lists `host` and what it
/// offers.
async fn app_seeing(node: client::Client, config: tui::TuiConfig, host: &[u8]) -> tui::App {
    let fleet = ui_runtime::Fleet::connect(node.clone(), client::SystemClock)
        .await
        .unwrap();
    let mut app = tui::App::new(node, fleet, config);
    // With what it offers: a new agent there picks from the host's
    // providers, and another host is listed, as trusted, before its own
    // entry has come over the link to say them.
    let mut fleet_changed = app.fleet.changed();
    tokio::time::timeout(PATIENCE, async {
        while app
            .fleet
            .state()
            .host(host)
            .is_none_or(|entry| entry.providers.is_empty())
        {
            tokio::select! {
                changed = fleet_changed.changed() => changed.expect("the fleet runs"),
                event = app.receiver.recv() => {
                    app.event(event.expect("the client's task answers"));
                }
            }
        }
    })
    .await
    .expect("the fleet lists the host and its providers");
    app
}

/// Starts a new agent from home, on `host` when one is named, its first
/// message "look at this" with a pasted image, and waits for the message to
/// reach the agent's chat: the agent's id, and the image's bytes and hash.
async fn start_with_a_file(app: &mut tui::App, host: Option<&[u8]>) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    use crossterm::event::KeyCode;
    use tui::setup::Item;

    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut fleet_changed = app.fleet.changed();
    press(app, KeyCode::Char('n'));
    // The draft takes its settings from the defaults as it first shows.
    terminal.draw(|frame| app.draw(frame)).unwrap();
    if let Some(host) = host {
        // As the host choice's value names a host: its id in hex. A folder
        // names a place on one machine, so another host's is chosen again.
        let value: String = host.iter().map(|byte| format!("{byte:02x}")).collect();
        let setup = app.home.open_setup().expect("a new agent is being set up");
        setup.pick(Item::Host, &value);
        setup.pick(Item::Folder, "/");
        terminal.draw(|frame| app.draw(frame)).unwrap();
    }
    let bytes = b"\x89PNG\r\n\x1a\nnot really an image".to_vec();
    app.home
        .paste_clipboard(tui::clipboard::ClipboardContent::Image {
            mime: "image/png".to_owned(),
            bytes: bytes.clone(),
        })
        .unwrap();
    for c in "look at this".chars() {
        press(app, KeyCode::Char(c));
    }
    press(app, KeyCode::Enter);

    let prompt = tokio::time::timeout(PATIENCE, async {
        loop {
            while let Ok(event) = app.receiver.try_recv() {
                app.event(event);
            }
            if fleet_changed.has_changed().unwrap_or(false) {
                fleet_changed.mark_unchanged();
                app.fleet_changed();
            }
            app.housekeep();
            let found = app.chat.as_ref().and_then(|chat| {
                chat.session
                    .state()
                    .transcript()
                    .iter()
                    .find(|held| matches!(held.class, ui_state::ItemClass::Prompt))
                    .map(|held| held.item.clone())
            });
            if let Some(found) = found {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the first message arrives");
    let agent = app.chat.as_ref().unwrap().view.agent_id.clone();
    assert!(prompt.text.contains("look at this"), "{prompt:?}");
    let Some(wire::attachment::Of::Image(blob)) = prompt
        .attachments
        .first()
        .and_then(|attachment| attachment.of.clone())
    else {
        panic!("the image is not on the message: {prompt:?}");
    };
    (agent, bytes, blob.hash)
}

/// A file pasted into a new agent's first message waits with the draft, and
/// reaches the agent with the words once the agent exists.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_pasted_into_a_new_agents_first_message_reaches_it() {
    let (net, node, config) = desk_of(&[]).await;
    let host = config.local_host.clone();
    let mut app = app_seeing(node.clone(), config, &host).await;
    let (agent, bytes, hash) = start_with_a_file(&mut app, None).await;
    let stored = node
        .sessions()
        .get_blob(&agent, &hash)
        .await
        .expect("the file is stored with the agent");
    assert_eq!(stored, bytes);

    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// Enter opens a new agent's chat at once, its first message drawn as sent.
/// A host that refuses the agent, here for a folder it does not have,
/// closes the chat back to the draft as it was written, with why, what was
/// being written in the chat after it.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_new_agent_comes_back_to_its_draft_with_why() {
    use crossterm::event::KeyCode;
    use tui::setup::Item;
    let (net, node, config) = desk_of(&[]).await;
    let host = config.local_host.clone();
    let mut app = app_seeing(node.clone(), config, &host).await;
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut screen = |app: &mut tui::App| {
        terminal.draw(|frame| app.draw(frame)).unwrap();
        screen_text(terminal.backend().buffer())
    };
    press(&mut app, KeyCode::Char('n'));
    screen(&mut app);
    app.home
        .open_setup()
        .expect("a new agent is being set up")
        .pick(Item::Folder, "/no/such/folder");
    for c in "look around".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);

    // The chat's opening is the first thing the press queues; the host's
    // answer takes a round trip after it.
    let opened = app.receiver.recv().await.unwrap();
    app.event(opened);
    assert!(app.chat.is_some(), "the chat opens at the press");
    let chat = screen(&mut app);
    assert!(chat.contains("look around"), "{chat}");
    assert!(!chat.contains("catching up"), "{chat}");
    for c in "then fix it".chars() {
        press(&mut app, KeyCode::Char(c));
    }

    tokio::time::timeout(PATIENCE, async {
        while app.chat.is_some() {
            let event = app.receiver.recv().await.unwrap();
            app.event(event);
        }
    })
    .await
    .expect("the refused agent's chat closes");
    let home = screen(&mut app);
    assert!(home.contains("look around"), "the draft is kept: {home}");
    assert!(home.contains("then fix it"), "and what followed: {home}");
    assert!(home.contains("/no/such/folder"), "and why: {home}");

    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// Every call a client made through its node, as its method and the
/// authority it was addressed to.
type Calls = std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>;

/// A client of `host`'s node that notes every call it makes in [`Calls`].
fn noting(net: &Net, host: &str) -> (client::Client, Calls) {
    use tonic::codegen::http;
    use tower::ServiceExt as _;
    let calls = Calls::default();
    let noted = calls.clone();
    let node = net.entrance(host).unwrap();
    let service = tower::service_fn(move |request: http::Request<tonic::body::Body>| {
        let authority = request
            .uri()
            .authority()
            .map_or_else(String::new, |authority| authority.to_string());
        noted
            .lock()
            .unwrap()
            .push((request.uri().path().to_owned(), authority));
        node.clone().oneshot(request)
    });
    (
        client::Client::in_memory(service, client::Surface::Terminal),
        calls,
    )
}

/// A new agent whose create got no answer may have been started: the person
/// stays in its chat, which says it is not known, and their words do not go
/// back to home's draft to be sent to a second agent.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_got_no_answer_stays_in_its_chat_and_says_so() {
    use crossterm::event::KeyCode;
    use tonic::codegen::http;
    use tower::ServiceExt as _;
    let (net, _, config) = desk_of(&[]).await;
    let desk = net.host("desk").unwrap().host_id;
    let node = net.entrance("desk").unwrap();
    let losing = tower::service_fn(move |request: http::Request<tonic::body::Body>| {
        let node = node.clone();
        async move {
            if request.uri().path().ends_with("/CreateAgent") {
                let lost = tonic::Status::aborted("the link to desk failed");
                return Ok(lost.into_http());
            }
            node.oneshot(request).await
        }
    });
    let client = client::Client::in_memory(losing, client::Surface::Terminal);
    let mut app = app_seeing(client, config, desk.as_bytes()).await;
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    press(&mut app, KeyCode::Char('n'));
    // The draft takes its settings from the defaults as it first shows.
    terminal.draw(|frame| app.draw(frame)).unwrap();
    for c in "say hello".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);
    // The chat opens, then its start's answer is lost.
    next_app_event(&mut app).await;
    next_app_event(&mut app).await;
    app.housekeep();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let screen = screen_text(terminal.backend().buffer());
    assert!(app.chat.is_some(), "the chat stays open:\n{screen}");
    assert!(screen.contains("say hello"), "{screen}");
    assert!(
        screen.contains("It isn’t known whether the agent started"),
        "{screen}"
    );
    assert!(
        !app.home.field_text(),
        "home has the words back to send again"
    );
    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// A new agent the laptop's terminal starts on desk is made by desk: the
/// create, the file its first message carries and the message itself are
/// each addressed to desk by its id, so laptop's node passes them on over
/// the link unread, and desk holds the agent, its file and its message.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_agent_on_another_host_and_its_first_message_are_addressed_to_that_host() {
    let net = Net::start(topology()).await.unwrap();
    let desk = net.host("desk").unwrap().host_id;
    let (laptop, calls) = noting(&net, "laptop");
    let config = tui::TuiConfig {
        working_dir: "/".into(),
        leader: 'a',
        theme: theme(),
        initial_chat: None,
        version: String::new(),
        local_host: net.host("laptop").unwrap().host_id.as_bytes().to_vec(),
        layout: None,
        system_clipboard: false,
        self_update: None,
    };
    let mut app = app_seeing(laptop, config, desk.as_bytes()).await;
    let (agent, bytes, hash) = start_with_a_file(&mut app, Some(desk.as_bytes())).await;

    let row = app.fleet.state().find(&agent).cloned().expect("listed");
    assert_eq!(row.host_id, desk.as_bytes(), "the agent is desk's");
    let held = node(&net, "desk")
        .sessions()
        .get_blob(&agent, &hash)
        .await
        .expect("desk holds the file");
    assert_eq!(held, bytes);
    let calls = calls.lock().unwrap().clone();
    for method in ["CreateAgent", "PutBlob", "SendInput"] {
        let to: Vec<&str> = calls
            .iter()
            .filter(|(path, _)| path.ends_with(&format!("AgentService/{method}")))
            .map(|(_, authority)| authority.as_str())
            .collect();
        assert!(
            !to.is_empty() && to.iter().all(|to| *to == wire::authority(&desk)),
            "{method} was addressed to {to:?}, not desk ({}): {calls:?}",
            wire::authority(&desk)
        );
    }

    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

// --- a suspended agent ---------------------------------------------------------

/// A message typed into a suspended agent's chat wakes it: Enter sends it
/// at once, and neither the header nor the composer ever says the agent
/// stopped or the message was not sent. They said "stopped" and "not sent:
/// it had exited", the host refusing a person's input to an agent with no
/// process as if it had exited, and the refusal made the chat read exited.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_typed_to_a_suspended_agent_wakes_it_and_never_reads_stopped() {
    use crossterm::event::KeyCode;
    let options = net_harness::NetOptions {
        launch: Some(std::sync::Arc::new(
            |_host: &str, launch: &mut node::Launch| {
                launch.experiments =
                    settings::experiments::Enabled::of(&[&settings::experiments::SUSPENSION]);
                launch.suspension = settings::experiments::suspension::Suspension {
                    after: Duration::from_millis(500),
                };
            },
        )),
        ..net_harness::NetOptions::default()
    };
    let net = Net::start_with(
        Topology::new().host("desk").agent(
            AgentDecl::new("napper", "desk")
                .kind(FakeKind::Claude)
                .steps(vec![text("Ready."), Step::TurnEnd])
                .prompt("go"),
        ),
        options,
    )
    .await
    .unwrap();
    let id = net.agent("napper").unwrap().id;
    let config = tui::TuiConfig {
        working_dir: "/".into(),
        leader: 'a',
        theme: theme(),
        initial_chat: None,
        version: String::new(),
        local_host: net.host("desk").unwrap().host_id.as_bytes().to_vec(),
        layout: None,
        system_clipboard: false,
        self_update: None,
    };
    let mut app = app_listing(node(&net, "desk"), config, &[id.as_bytes()]).await;
    open_chat(&mut app, id.as_bytes()).await;
    let suspended = |app: &tui::App| {
        app.fleet
            .state()
            .find(id.as_bytes())
            .is_some_and(|agent| agent.exit_cause() == wire::ExitCause::Suspended)
    };
    tokio::time::timeout(PATIENCE, async {
        while !suspended(&app) {
            app.housekeep();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("napper suspends");
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let screen = screen_text(terminal.backend().buffer());
    assert!(
        !screen.contains("stopped"),
        "suspended, it reads stopped:\n{screen}"
    );

    for c in "wake up".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);
    tokio::time::timeout(PATIENCE, async {
        loop {
            app.housekeep();
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let screen = screen_text(terminal.backend().buffer());
            assert!(
                !screen.contains("stopped") && !screen.contains("not sent"),
                "the message to the suspended agent read as refused:\n{screen}"
            );
            // The session's state is a lock: let go of it before waiting,
            // or the send it would block stalls the runtime's timers.
            let done = {
                let state = app.chat.as_ref().unwrap().session.state();
                let taken = state.transcript().iter().any(|held| {
                    held.item.text.contains("wake up") && !held.item.input_id.is_empty()
                });
                taken && ui_view::prompts_underway(&state).is_empty()
            };
            if done {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        let state = app.chat.as_ref().unwrap().session.state();
        let items: Vec<String> = state
            .transcript()
            .iter()
            .map(|held| format!("{:?} {:?}", held.item.key, held.item.text))
            .collect();
        let agent = state.agent();
        panic!(
            "the woken agent did not take the message: {} prompts underway, the inputs \
             {:?}, the agent {:?} {:?} at incarnation {}, its items {items:?}",
            ui_view::prompts_underway(&state).len(),
            state.inputs(),
            agent.lifecycle(),
            agent.exit_cause(),
            agent.incarnation,
        );
    });
    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

// --- an agent's review from another device ---------------------------------

/// The store the desk's repository holds when the net starts: ten lines,
/// committed.
const STORE: &str = "\
pub struct Store {
    file: File,
}

impl Store {
    pub fn open(path: &Path) -> Store {
        let file = File::open(path).unwrap();
        Store { file }
    }
}
";

/// [`STORE`] with enough after it that a change near its top leaves lines
/// hidden.
fn store() -> String {
    let notes: String = (11..=60).map(|line| format!("// note {line}\n")).collect();
    format!("{STORE}{notes}")
}

/// A desk with `worker` in its repository `site`, and a laptop linked to it
/// whose terminal client has the worker's chat open.
async fn worker_from_the_laptop() -> (Net, tui::App, std::path::PathBuf) {
    let topology = Topology::new()
        .host_decl(net_harness::HostDecl {
            name: "desk".to_owned(),
            repositories: vec!["site".to_owned()],
            files: [("site/src/store.rs".to_owned(), store())].into(),
            ..net_harness::HostDecl::default()
        })
        .host("laptop")
        .link("desk", "laptop")
        .agent(net_harness::AgentDecl {
            repository: Some("site".to_owned()),
            ..AgentDecl::new("worker", "desk")
                .kind(FakeKind::Claude)
                .steps(vec![
                    text("Ready."),
                    Step::TurnEnd,
                    text("Read it."),
                    Step::TurnEnd,
                ])
                .prompt("go")
        });
    let net = Net::start(topology).await.unwrap();
    net.settle("worker").await.unwrap();
    let site = net
        .host("desk")
        .unwrap()
        .work
        .with_file_name("repositories")
        .join("site");
    // The agent's change: the open no longer unwraps.
    std::fs::write(
        site.join("src/store.rs"),
        store().replace(
            "File::open(path).unwrap();",
            "File::open(path).expect(\"the store opens\");",
        ),
    )
    .unwrap();
    let id = net.agent("worker").unwrap().id;
    let config = tui::TuiConfig {
        working_dir: "/".into(),
        leader: 'a',
        theme: theme(),
        initial_chat: None,
        version: String::new(),
        local_host: net.host("laptop").unwrap().host_id.as_bytes().to_vec(),
        layout: None,
        system_clipboard: false,
        self_update: None,
    };
    let mut app = app_listing(node(&net, "laptop"), config, &[id.as_bytes()]).await;
    open_chat(&mut app, id.as_bytes()).await;
    (net, app, site)
}

/// Runs the client as its loop does, housekeeping, drawing and applying
/// what its tasks answer, until `done` holds of it and its screen.
async fn until(app: &mut tui::App, what: &str, done: impl Fn(&tui::App, &str) -> bool) -> String {
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    let deadline = tokio::time::Instant::now() + PATIENCE;
    loop {
        app.housekeep();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let screen = screen_text(terminal.backend().buffer());
        if done(app, &screen) {
            return screen;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "waited for {what}; the screen:\n{screen}"
        );
        if let Ok(Some(event)) =
            tokio::time::timeout(Duration::from_millis(50), app.receiver.recv()).await
        {
            app.event(event);
        }
    }
}

fn review_page(app: &tui::App) -> Option<&tui::chat::review::Page> {
    let chat = app.chat.as_ref()?;
    chat.view
        .review_page
        .as_ref()
        .filter(|_| chat.view.tool() == Some(tui::chat::tool::Tool::Review))
}

/// The sent round open over the chat.
fn round_page(app: &tui::App) -> Option<&tui::chat::review::Page> {
    let chat = app.chat.as_ref()?;
    chat.view.round.as_ref().map(|(_, page)| page)
}

/// Clicks the sent review's chip in the chat's feed, where `screen` drew
/// it.
fn click_sent_review(app: &mut tui::App, screen: &str) {
    use crossterm::event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

    let (row, column) = screen
        .lines()
        .enumerate()
        .find_map(|(row, line)| {
            let at = line.find("[review · 1 comment]")?;
            Some((row, line[..at].chars().count()))
        })
        .unwrap_or_else(|| panic!("no sent review in the feed:\n{screen}"));
    for kind in [
        MouseEventKind::Down(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
    ] {
        app.input(Event::Mouse(MouseEvent {
            kind,
            column: column as u16 + 2,
            row: row as u16,
            modifiers: KeyModifiers::NONE,
        }));
    }
}

fn row_key(app: &tui::App) -> String {
    let page = review_page(app).expect("the page is open");
    page.page().rows[page.cursor()].key.clone()
}

fn drafts(app: &tui::App) -> Vec<String> {
    use ui_view::{ReviewCommentState, ReviewRowOf};
    let Some(page) = review_page(app) else {
        return Vec::new();
    };
    (page.page().rows.iter())
        .filter_map(|row| match &row.of {
            ReviewRowOf::Comment(comment) if comment.state == ReviewCommentState::Draft => {
                Some(comment.text.clone())
            }
            _ => None,
        })
        .collect()
}

/// The snapshot the review page shows.
fn snapshot(app: &tui::App) -> Option<String> {
    Some(review_page(app)?.page().header.as_ref()?.snapshot.clone())
}

/// docs/guide/use/terminal.md, "Reviewing changes": a person on the laptop
/// opens the review of an agent on the desk, carried to the desk like any
/// host service, reads its files, loads more lines, comments on a changed
/// line and sees the draft; the laptop's copy of the agent's row carries
/// the drafts to the composer's chip, and sending carries them to the
/// agent. The sent review in the chat opens the round it closed, its
/// comment on its file; starting over leaves a first look, and the sent
/// review then opens the text the agent read.
#[tokio::test(flavor = "multi_thread")]
async fn a_person_on_the_laptop_reviews_the_desks_agent() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    let (net, mut app, _site) = worker_from_the_laptop().await;
    // The leader, then `r`.
    app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    press(&mut app, KeyCode::Char('r'));

    // Open, then GetFiles: the file's change, under where it sits.
    let screen = until(&mut app, "the review's files", |app, _| {
        review_page(app).is_some_and(|page| {
            page.page()
                .rows
                .iter()
                .any(|row| row.key == "l/src/store.rs/0/7")
        })
    })
    .await;
    assert!(screen.contains("src/store.rs"), "{screen}");
    assert!(
        screen.contains("File::open(path).expect(\"the store opens\");"),
        "{screen}"
    );
    assert!(screen.contains("0 of 1 read"), "{screen}");

    // Hidden lines below the change, read from the snapshot.
    let hidden = |app: &tui::App| {
        let page = review_page(app).expect("the page is open");
        page.page().rows.iter().find_map(|row| match &row.of {
            ui_view::ReviewRowOf::Break(gap) => Some(gap.hidden),
            _ => None,
        })
    };
    let before = hidden(&app).expect("lines are hidden below the change");
    for _ in 0..40 {
        if row_key(&app).starts_with("b/") {
            break;
        }
        press(&mut app, KeyCode::Char('j'));
    }
    press(&mut app, KeyCode::Enter);
    until(&mut app, "twenty lines more", |app, screen| {
        hidden(app) == Some(before - 20) && screen.contains("// note 20")
    })
    .await;

    // A comment on the changed line.
    for _ in 0..40 {
        if row_key(&app) == "l/src/store.rs/0/7" {
            break;
        }
        press(&mut app, KeyCode::Char('k'));
    }
    assert_eq!(row_key(&app), "l/src/store.rs/0/7");
    press(&mut app, KeyCode::Char('c'));
    for c in "say why the store must open".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);
    let screen = until(&mut app, "the draft on the page", |app, screen| {
        drafts(app) == ["say why the store must open"] && !screen.contains("saving…")
    })
    .await;
    assert!(screen.contains("▎ Draft"), "{screen}");
    assert!(screen.contains("▎ say why the store must open"), "{screen}");

    // Back in the chat, the chip comes from the laptop's copy of the row.
    press(&mut app, KeyCode::Char('q'));
    until(&mut app, "the review chip", |_, screen| {
        screen.contains("[review · 1 comment ✕]")
    })
    .await;

    // Sending carries exactly the draft, as the agent reads it.
    for c in "have a look".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);
    let sent = |app: &tui::App| {
        let chat = app.chat.as_ref()?;
        let state = chat.session.state();
        state.inputs().iter().find_map(|input| match &input.what {
            ui_state::InputWhat::Prompt { text, attachments }
                if text.starts_with("have a look") =>
            {
                attachments.iter().find_map(|attachment| {
                    Some((ui_view::sent_review::entry(attachment)?, attachment.clone()))
                })
            }
            _ => None,
        })
    };
    until(&mut app, "the prompt carrying the review", |app, _| {
        sent(app).is_some()
    })
    .await;
    let (entry, attachment) = sent(&app).unwrap();
    assert_eq!(entry.comments.len(), 1);
    assert_eq!(entry.round, 1);
    let Some(wire::attachment::Of::Text(read)) = &attachment.of else {
        panic!("a sent review is text the agent reads");
    };
    assert!(
        read.text.contains("## src/store.rs, line 7"),
        "{}",
        read.text
    );
    assert!(
        read.text.contains("say why the store must open"),
        "{}",
        read.text
    );

    // The sent review in the chat opens its round, read from the desk:
    // the comment, sent in round 1, on its file, to read only. The agent's
    // reply says the desk accepted the message and closed the round.
    let screen = until(&mut app, "the sent review in the feed", |_, screen| {
        screen.contains("have a look [review · 1 comment]") && screen.contains("Read it.")
    })
    .await;
    let given = net.provider_input("worker").unwrap().join("\n");
    assert!(
        given.contains("have a look") && given.contains("say why the store must open"),
        "the agent was not given the comment: {given}"
    );
    click_sent_review(&mut app, &screen);
    let screen = until(&mut app, "the round", |app, _| {
        round_page(app).is_some_and(|page| {
            page.page().rows.iter().any(|row| {
                matches!(&row.of, ui_view::ReviewRowOf::Comment(comment)
                    if comment.text == "say why the store must open"
                        && comment.state == ui_view::ReviewCommentState::Sent { round: 1 })
            })
        })
    })
    .await;
    assert!(screen.contains("Review, round 1"), "{screen}");
    assert!(screen.contains("src/store.rs"), "{screen}");
    assert!(screen.contains("▎ say why the store must open"), "{screen}");
    assert!(
        !screen.contains("delete"),
        "a round is read only:\n{screen}"
    );
    press(&mut app, KeyCode::Char('c'));
    assert!(
        round_page(&app).is_some_and(|page| !page.editing()),
        "a round takes no comment"
    );
    press(&mut app, KeyCode::Char('q'));
    until(&mut app, "the chat again", |app, screen| {
        round_page(app).is_none() && screen.contains("have a look [review · 1 comment]")
    })
    .await;

    // Starting over: asked first, then a first look again.
    app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    press(&mut app, KeyCode::Char('r'));
    until(&mut app, "the page again", |app, _| {
        review_page(app).is_some()
    })
    .await;
    press(&mut app, KeyCode::Char('S'));
    press(&mut app, KeyCode::Enter);
    let screen = until(&mut app, "a first look after starting over", |app, _| {
        let header = review_page(app).and_then(|page| page.page().header.as_ref());
        header.is_some_and(|header| {
            (header.rounds, header.sent, header.drafts) == (0, 0, 0) && header.files > 0
        })
    })
    .await;
    assert!(!screen.contains("Draft"), "{screen}");

    // The round went with the review: the sent review shows what the agent
    // read.
    press(&mut app, KeyCode::Char('q'));
    let screen = until(&mut app, "the chat after starting over", |_, screen| {
        screen.contains("have a look [review · 1 comment]")
    })
    .await;
    click_sent_review(&mut app, &screen);
    let screen = until(&mut app, "the text the agent read", |_, screen| {
        screen.contains("no longer holds this round")
    })
    .await;
    assert!(screen.contains("## src/store.rs, line 7"), "{screen}");
    assert!(screen.contains("say why the store must open"), "{screen}");

    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// docs/guide/use/files.md: a person on the laptop looks through the files
/// of an agent on the desk, carried there like any host service: finds one
/// by name and one by what it says, reads what the agent changed in it, and
/// puts lines of it in the message; and marks the change read in Review.
#[tokio::test(flavor = "multi_thread")]
async fn a_person_on_the_laptop_looks_through_the_desks_files() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    let (net, mut app, _site) = worker_from_the_laptop().await;
    let leader = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
    app.key(leader);
    press(&mut app, KeyCode::Char('f'));
    until(&mut app, "the folder's tree", |_, screen| {
        screen.contains("Files") && screen.contains("▸ src/")
    })
    .await;

    // By name, then into it: the agent's changed line marked.
    press(&mut app, KeyCode::Char('/'));
    for c in "store".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    until(&mut app, "the file by its name", |_, screen| {
        screen.contains("store.rs  src") && screen.contains("+1 −1")
    })
    .await;
    press(&mut app, KeyCode::Enter);
    let screen = until(&mut app, "the file", |_, screen| {
        screen.contains("File::open(path).expect(\"the") && screen.contains("7▎")
    })
    .await;
    assert!(screen.contains("src/store.rs"), "{screen}");

    // By what it says.
    press(&mut app, KeyCode::Char('/'));
    for c in "note 33".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    until(&mut app, "the line it is on", |_, screen| {
        screen.contains("store.rs:33") && screen.contains("// note 33")
    })
    .await;
    press(&mut app, KeyCode::Enter);
    until(&mut app, "the file at that line", |_, screen| {
        screen.contains("33  // note 33") && screen.contains("34  // note 34")
    })
    .await;

    // Two lines of it into the message.
    press(&mut app, KeyCode::Char('v'));
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('a'));
    until(&mut app, "the lines in the message", |_, screen| {
        screen.contains("› src/store.rs:33-34")
    })
    .await;

    // The change, read.
    app.key(leader);
    press(&mut app, KeyCode::Char('r'));
    until(&mut app, "the review", |_, screen| {
        screen.contains("0 of 1 read")
    })
    .await;
    press(&mut app, KeyCode::Char('x'));
    until(&mut app, "the mark", |_, screen| {
        screen.contains("1 of 1 read")
    })
    .await;
    // It is the desk's: the page opened again has it.
    press(&mut app, KeyCode::Char('q'));
    app.key(leader);
    press(&mut app, KeyCode::Char('r'));
    press(&mut app, KeyCode::Char('r'));
    until(&mut app, "the mark kept", |_, screen| {
        screen.contains("1 of 1 read")
    })
    .await;

    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}

/// Following the agent's row: the agent changing code after the page
/// opened marks it stale, without the page changing under the reader, and
/// `r` refreshes onto the code as it is now.
#[tokio::test(flavor = "multi_thread")]
async fn the_open_review_follows_the_agents_row() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    let (net, mut app, site) = worker_from_the_laptop().await;
    app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    press(&mut app, KeyCode::Char('r'));
    until(&mut app, "the review's files", |app, _| {
        review_page(app)
            .is_some_and(|page| page.to_fetch().is_empty() && page.page().header.is_some())
    })
    .await;
    let first = snapshot(&app);

    // The agent changes more and ends a turn: its row says the tree moved.
    std::fs::write(site.join("src/new.rs"), "pub fn new() {}\n").unwrap();
    let worker = net.agent("worker").unwrap();
    net.person("desk")
        .await
        .unwrap()
        .agent(worker)
        .send_input(net_harness::prompt(worker.kind, b"again-1", "again"))
        .await
        .unwrap();
    let screen = until(&mut app, "the page marked stale", |_, screen| {
        screen.contains("The agent changed code since this snapshot")
    })
    .await;
    assert!(
        !screen.contains("src/new.rs"),
        "nothing changes under the reader:\n{screen}"
    );
    assert_eq!(snapshot(&app), first);

    press(&mut app, KeyCode::Char('r'));
    let screen = until(&mut app, "the refreshed page", |app, screen| {
        screen.contains("src/new.rs") && snapshot(app) != first
    })
    .await;
    assert!(!screen.contains("changed code since"), "{screen}");

    drop(app);
    tokio::time::timeout(Duration::from_secs(60), net.shutdown())
        .await
        .expect("the net shuts down")
        .unwrap();
}
