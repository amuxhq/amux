//! The app runtime against a real node in process, running an agent on a
//! fake provider: the host is woken once per turn, hears what moved as a
//! delta, reads rows by key and acts on the chat.

use std::sync::Arc;
use std::time::Duration;

use app_runtime::values::{
    ActOutcome, AgentAct, ChatDelta, Draft, DraftAttachment, DraftPart, HeldFile, KeysMoved,
    NewAgent, ReviewChange, ReviewOutcome, StartOutcome,
};
use app_runtime::{AppRuntime, Chat, Wake};
use client::{RpcError, SystemClock};
use net_harness::{AgentDecl, FakeKind, Net, Topology};
use provider_fakes::script::{Ask, Question, Step, Tool, ToolClass};
use tokio::sync::mpsc;
use ui_state::{AgentKey, InputState, PhaseView, Refusal};
use ui_view::{
    AskBody, ChoiceOutcome, DevicePlace, QuestionResponse, ReviewBanner, RowKind, SettingChange,
};

const PATIENCE: Duration = Duration::from_secs(20);

fn text(text: &str) -> Step {
    Step::Text {
        chunks: vec![text.to_owned()],
    }
}

fn topology() -> Topology {
    let steps = vec![
        text("turn one"),
        Step::TurnEnd,
        Step::Ask(Ask::Permission(Tool {
            name: None,
            class: ToolClass::Consequential,
            input: None,
            outcome: Default::default(),
            wait_for: None,
        })),
        text("ran it"),
        Step::TurnEnd,
        Step::Ask(Ask::Question {
            questions: vec![
                Question {
                    question: "Which suite?".into(),
                    header: "Suite".into(),
                    options: vec!["unit".into(), "full".into()],
                    multi_select: false,
                    other: false,
                    secret: false,
                },
                Question {
                    question: "Which platforms?".into(),
                    header: "Platforms".into(),
                    options: vec!["mac".into(), "linux".into(), "windows".into()],
                    multi_select: true,
                    other: false,
                    secret: false,
                },
            ],
        }),
        text("answered"),
        Step::TurnEnd,
        text("turn four"),
        Step::TurnEnd,
    ];
    Topology::new().host("desk").agent(
        AgentDecl::new("worker", "desk")
            .kind(FakeKind::Claude)
            .steps(steps)
            .prompt("go"),
    )
}

/// The host's side: wakes land on a channel, as a main thread's queue.
struct Host {
    wakes: mpsc::UnboundedReceiver<Wake>,
    /// Wakes taken off the queue while looking for a chat's, still owed.
    held: Vec<Wake>,
}

async fn open(net: &Net) -> (AppRuntime, Host) {
    let (runtime, host) = connect(net).await;
    runtime.fleet_opening();
    (runtime, host)
}

/// The runtime, with home not yet opened.
async fn connect(net: &Net) -> (AppRuntime, Host) {
    let node = client::Client::in_memory(net.entrance("desk").unwrap(), client::Surface::Ios);
    connect_by(net, node).await
}

async fn connect_by(net: &Net, node: client::Client) -> (AppRuntime, Host) {
    let (sender, wakes) = mpsc::unbounded_channel();
    let wake = Arc::new(move |wake: Wake| {
        let _ = sender.send(wake);
    });
    let local = net.host("desk").unwrap().host_id.as_bytes().to_vec();
    let runtime = AppRuntime::open(node, Arc::new(SystemClock), local, wake)
        .await
        .unwrap();
    (
        runtime,
        Host {
            wakes,
            held: Vec::new(),
        },
    )
}

impl Host {
    /// Waits for the next wake naming `wanted`.
    async fn next(&mut self, wanted: Wake) {
        if let Some(at) = self.held.iter().position(|wake| *wake == wanted) {
            self.held.remove(at);
            return;
        }
        tokio::time::timeout(PATIENCE, async {
            loop {
                if self.wakes.recv().await.expect("the runtime is open") == wanted {
                    return;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("never woken for {wanted:?}"))
    }

    /// One of the host's turns: the next wake naming `chat`, and what it
    /// brought, if anything drawn moved. Every wake for the chat already
    /// queued is answered by this take too. A second one can be there
    /// without the runtime waking twice for one batch: an update landing
    /// between the last turn's drain and its take sent a wake whose batch
    /// that take carried off, and the next update woke the host again. One
    /// wake per take is the coalescer's own promise, tested beside it.
    async fn turn(&mut self, chat: &Chat) -> Option<ChatDelta> {
        let wanted = Wake::Chat(chat.id());
        self.next(wanted).await;
        while let Ok(wake) = self.wakes.try_recv() {
            if wake != wanted {
                // Another wake's turn is still owed; keep it for its taker.
                self.held.push(wake);
            }
        }
        chat.delta()
    }

    /// Takes what is pending for `chat` on the wakes already queued for it,
    /// so no wake is left behind for a batch taken without one.
    fn settle(&mut self, chat: &Chat) {
        let wanted = Wake::Chat(chat.id());
        while let Ok(wake) = self.wakes.try_recv() {
            self.held.push(wake);
        }
        self.held.retain(|wake| *wake != wanted);
        chat.delta();
    }
}

/// Waits for the chat to have read the draft this device kept: a chat
/// opens without waiting for it.
async fn draft_read(chat: &Chat) {
    tokio::time::timeout(PATIENCE, async {
        while !chat.draft_known() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the kept draft is read");
}

/// Opens a chat as the host's model does: the opening hands it over whole.
async fn opened(runtime: &AppRuntime, agent: &AgentKey) -> Arc<Chat> {
    let chat = runtime.open_chat(agent).await.unwrap();
    chat.opening();
    chat
}

/// Starts an agent as a client does and waits for its host's answer: the
/// key its chat opened on, which the agent was made under.
async fn started(runtime: &AppRuntime, agent: NewAgent) -> AgentKey {
    let key = runtime.start_agent(agent);
    match runtime.start_answer(&key).await {
        Some(StartOutcome::Started { agent }) if agent == key => key,
        other => panic!("the agent did not start: {other:?}"),
    }
}

fn worker(net: &Net) -> AgentKey {
    let agent = net.agent("worker").unwrap();
    AgentKey {
        host: agent.host_id.as_bytes().to_vec(),
        agent: agent.id.as_bytes().to_vec(),
    }
}

/// Takes changes on every wake until `check` holds over the held rows.
async fn until(host: &mut Host, chat: &Chat, what: &str, mut check: impl FnMut(&Chat) -> bool) {
    let wake = Wake::Chat(chat.id());
    let found = tokio::time::timeout(PATIENCE, async {
        loop {
            if check(chat) {
                return;
            }
            host.next(wake).await;
            chat.delta();
        }
    })
    .await;
    if found.is_err() {
        let keys = chat.keys();
        let rows: Vec<String> = chat
            .rows_for(&keys)
            .iter()
            .map(|row| format!("{:?}", row.kind))
            .collect();
        panic!(
            "never saw {what}; caught up {}, rows: {rows:?}",
            chat.frame().caught_up
        );
    }
}

/// The chat is caught up and its agent idle: a turn it started has ended.
fn ended(chat: &Chat) -> bool {
    let frame = chat.frame();
    frame.caught_up && matches!(frame.phase, PhaseView::Idle)
}

/// Opens every finished turn the chat draws folded, so its work draws.
fn open_finished_turns(chat: &Chat) {
    for row in chat.feed().rows {
        if let RowKind::TurnLine(line) = row.kind
            && !line.open
        {
            chat.toggle_turn_id(line.turn);
        }
    }
}

fn says(chat: &Chat, wanted: &str) -> bool {
    let keys = chat.keys();
    chat.rows_for(&keys)
        .iter()
        .any(|row| format!("{:?}", row.kind).contains(wanted))
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_wait_for_the_hosts_turn_and_rows_are_read_by_key() {
    let net = Net::start(topology()).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let fleet = runtime.fleet_view();
    assert_eq!(fleet.sections.len(), 1, "{fleet:?}");
    let rows = &fleet.sections[0].rows;
    assert_eq!(rows.len(), 1, "{fleet:?}");
    assert_eq!(rows[0].card.name, "worker");
    let hosts = runtime.hosts();
    assert!(
        hosts
            .iter()
            .any(|host| host.place == DevicePlace::ThisDevice && host.name == "desk"),
        "{hosts:?}"
    );

    let chat = opened(&runtime, &worker(&net)).await;
    // The whole first turn, its end and the idle that follows it: a prompt
    // sent before the turn ends queues behind it instead of being sent.
    until(&mut host, &chat, "the first turn to end", |chat| {
        let frame = chat.frame();
        frame.caught_up && matches!(frame.phase, PhaseView::Idle) && says(chat, "turn one")
    })
    .await;
    // What the turn left is handed over before the next one starts.
    host.settle(&chat);
    let before = chat.keys();

    let sent = chat.send(&Draft::words("please run it")).await;
    assert!(
        matches!(sent.state, InputState::Settled | InputState::Sent),
        "{sent:?}"
    );
    // Many updates land between the host's turns; each turn is one wake,
    // and no wake is owed until the host takes what the last one brought.
    // A delta's rows are of ids the host holds once it applies the delta's
    // splices: a new id comes with its row, so the host reads none as it
    // draws.
    // The ask is waited for as a delta brings it, not in the live state: an
    // ask landing just after a turn's take is live before any delta says so.
    let mut held = before.clone();
    let card = tokio::time::timeout(PATIENCE, async {
        loop {
            if let Some(delta) = host.turn(&chat).await {
                let was = held.clone();
                if let Some(moved) = delta.keys {
                    moved_keys(&mut held, moved);
                }
                for key in held.iter().filter(|key| !was.contains(key)) {
                    assert!(
                        delta.rows.iter().any(|row| &row.id == key),
                        "no row came with the new id {key}"
                    );
                }
                for row in &delta.rows {
                    assert!(
                        held.contains(&row.id),
                        "a row for {} the host does not hold",
                        row.id
                    );
                }
                if let Some(card) = delta.ask.and_then(|moved| moved.card) {
                    return card;
                }
            }
        }
    })
    .await
    .expect("the permission ask");
    assert_eq!(chat.keys(), held);
    assert!(held.starts_with(&before), "{before:?} then {held:?}");
    let above: Vec<String> = held[before.len()..].to_vec();
    assert!(!above.is_empty());
    let rows = chat.rows_for(&above);
    assert_eq!(
        rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>(),
        above
    );
    assert!(
        rows.iter()
            .any(|row| matches!(row.kind, RowKind::Prompt { .. }))
    );

    // Allow once, by the choice's position on the card.
    assert!(matches!(card.body, AskBody::Command { .. }), "{card:?}");
    let allow = card
        .choices
        .iter()
        .position(|choice| choice.outcome == ChoiceOutcome::AllowOnce)
        .expect("allow once is offered");
    assert_eq!(
        chat.answer_choice("some other ask", allow, "").await,
        ActOutcome::Rejected(Refusal::of(wire::Refusal::ClosedAsk))
    );
    assert_eq!(
        chat.answer_choice(&card.key, allow, "").await,
        ActOutcome::Done
    );
    until(&mut host, &chat, "the call to run", |chat| {
        chat.ask_card().is_none() && says(chat, "ran it")
    })
    .await;
    // The call's row is in the turn's work, which folds away once the
    // turn ends: open every finished turn to find it, and keep the row
    // found, since the turn may end before the rows are read again.
    let mut decided = None;
    until(&mut host, &chat, "the decision as a row", |chat| {
        open_finished_turns(chat);
        decided = chat
            .feed()
            .rows
            .into_iter()
            .find(|row| row.decision.is_some());
        decided.is_some()
    })
    .await;
    let decided = decided.expect("the decision lands as a row");
    assert_eq!(decided.id, card.item_key);

    // Questions: one pick per question, in order.
    chat.send(&Draft::words("ask me")).await;
    let card = tokio::time::timeout(PATIENCE, async {
        loop {
            if let Some(card) = chat.ask_card() {
                return card;
            }
            host.next(Wake::Chat(chat.id())).await;
            chat.delta();
        }
    })
    .await
    .expect("the question ask");
    let AskBody::Question(questions) = &card.body else {
        panic!("{card:?}");
    };
    assert_eq!(questions.len(), 2);
    assert!(questions[1].multi_select);
    let given = [vec![1], vec![0, 2]].map(|picked| QuestionResponse {
        picked,
        ..QuestionResponse::default()
    });
    assert_eq!(
        chat.answer_questions(&card.key, &given).await,
        ActOutcome::Done
    );
    // The answered question is in the turn's work too, folded away if the
    // turn has ended by the time its answer is read.
    until(&mut host, &chat, "the answers", |chat| {
        open_finished_turns(chat);
        chat.ask_card().is_none()
            && says(chat, "answered")
            && says(chat, "full")
            && says(chat, "windows")
    })
    .await;

    drop(chat);
    net.shutdown().await.unwrap();
}

/// A chat opened again holds what the last held: a live agent's from the
/// session the fleet keeps, an exited one's from a fresh session whose
/// opening tail holds its short history whole.
#[tokio::test(flavor = "multi_thread")]
async fn a_chat_opened_again_holds_what_the_last_held() {
    let net = Net::start(topology()).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let chat = opened(&runtime, &worker(&net)).await;
    // The whole first turn, its end included: a row landing after the list
    // is taken would be paged in below but missing from it.
    until(&mut host, &chat, "the first turn to end", |chat| {
        ended(chat) && says(chat, "turn one")
    })
    .await;
    let everything = chat.keys();
    assert!(everything.len() >= 2, "{everything:?}");
    drop(chat);

    // A live agent's session stays with the fleet, holding its newest
    // rows: a chat opened again starts from them.
    let chat = opened(&runtime, &worker(&net)).await;
    assert_eq!(chat.keys(), everything);
    drop(chat);

    // An exited agent's session goes with its last chat; the next chat
    // opens a fresh one with its own tail.
    runtime
        .agent_act(&worker(&net), &AgentAct::Close)
        .await
        .unwrap();
    // The fleet's state takes the exit before the fleet drops the session,
    // and it says it changed once it has done both: read between the two,
    // the state says exited while the session is still held. So the wait is
    // for both, and a session that never goes fails it.
    let mut changed = runtime.fleet().changed();
    tokio::time::timeout(PATIENCE, async {
        loop {
            let exited = runtime
                .fleet()
                .state()
                .agent(&worker(&net))
                .is_some_and(|agent| agent.lifecycle() == wire::Lifecycle::Exited);
            if exited && runtime.fleet().session(&worker(&net)).is_none() {
                return;
            }
            changed.changed().await.unwrap();
        }
    })
    .await
    .expect("the worker exits and its session goes with it");
    let chat = runtime.open_chat(&worker(&net)).await.unwrap();
    let Some(KeysMoved::Reload(held)) = chat.opening().keys else {
        panic!("an opening hands the window over whole");
    };
    assert_eq!(held, chat.keys());
    until(&mut host, &chat, "the exit", |chat| chat.frame().caught_up).await;
    assert_eq!(chat.keys(), everything);
    assert!(!chat.frame().has_older);
    net.shutdown().await.unwrap();
}

/// A chat opens with the rows this device holds: here the chat of an
/// exited agent, whose session goes with each chat and is opened anew, and
/// whose long turn is one entry, folded to its opener, its line and its
/// answer. Opened again and again, every chat comes to hold the same rows
/// without the host asking.
#[tokio::test(flavor = "multi_thread")]
async fn a_reopened_chat_of_an_exited_agent_holds_its_rows_at_once() {
    // A turn of many rows, which the opening carries folded.
    let steps = (0..60)
        .flat_map(|row| {
            let tool = Tool {
                name: None,
                class: ToolClass::Exploration,
                input: None,
                outcome: Default::default(),
                wait_for: None,
            };
            [text(&format!("row {row}")), Step::Tool(tool)]
        })
        .chain([Step::TurnEnd])
        .collect();
    let topology = Topology::new().host("desk").agent(
        AgentDecl::new("worker", "desk")
            .kind(FakeKind::Claude)
            .steps(steps)
            .prompt("go"),
    );
    let net = Net::start(topology).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let chat = opened(&runtime, &worker(&net)).await;
    until(&mut host, &chat, "the turn to end", |chat| {
        ended(chat) && says(chat, "row 59")
    })
    .await;
    drop(chat);
    runtime
        .agent_act(&worker(&net), &AgentAct::Close)
        .await
        .unwrap();
    let mut changed = runtime.fleet().changed();
    tokio::time::timeout(PATIENCE, async {
        loop {
            let exited = runtime
                .fleet()
                .state()
                .agent(&worker(&net))
                .is_some_and(|agent| agent.lifecycle() == wire::Lifecycle::Exited);
            if exited {
                return;
            }
            changed.changed().await.unwrap();
        }
    })
    .await
    .expect("the worker exits");
    let chat = opened(&runtime, &worker(&net)).await;
    until(&mut host, &chat, "the exit", |chat| chat.frame().caught_up).await;
    let everything = chat.keys();
    assert!(
        says(&chat, "row 59") && !says(&chat, "row 0"),
        "{everything:?}"
    );
    drop(chat);

    for opening in 0..100 {
        assert!(runtime.fleet().session(&worker(&net)).is_none());
        let chat = opened(&runtime, &worker(&net)).await;
        until(
            &mut host,
            &chat,
            &format!("opening {opening}'s tail"),
            |chat| chat.keys() == everything,
        )
        .await;
        drop(chat);
    }
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_draft_outlives_its_chat_with_this_devices_daemon() {
    let net = Net::start(topology()).await.unwrap();
    let (runtime, _host) = open(&net).await;
    let agent = worker(&net);
    let chat = opened(&runtime, &agent).await;
    draft_read(&chat).await;
    assert_eq!(chat.kept_draft(), None, "nothing was kept yet");
    chat.keep_draft(&Draft::words("first"));
    chat.keep_draft(&Draft::words("half typed"));
    drop(chat);

    // Reopened at once, the chat reads its draft after the saves before it
    // and hands it to the host once: in the opening when the read was done
    // by then, else in the delta after it.
    let chat = runtime.open_chat(&agent).await.unwrap();
    let opening = chat.opening();
    draft_read(&chat).await;
    assert_eq!(chat.kept_draft(), Some(Draft::words("half typed")));
    let handed = opening
        .kept_draft
        .or_else(|| chat.delta().and_then(|delta| delta.kept_draft));
    assert_eq!(
        handed,
        Some(Draft::words("half typed")),
        "the draft is handed over"
    );
    assert_eq!(
        chat.delta().and_then(|delta| delta.kept_draft),
        None,
        "once"
    );
    chat.keep_draft(&Draft::default());
    drop(chat);
    let chat = opened(&runtime, &agent).await;
    draft_read(&chat).await;
    assert_eq!(chat.kept_draft(), None, "an emptied draft is forgotten");
    net.shutdown().await.unwrap();
}

/// The phone's dump, which Export Diagnostics shares and a person's report
/// sends, is the one bundle: the fleet's part, the record of the chat on
/// screen, the core's and the agent's records, and none of what anybody
/// wrote (the agent's name, folder and branch, its prompts, a tool's file
/// name, input and output, and the replies) in any of its files.
#[tokio::test(flavor = "multi_thread")]
async fn the_phones_dump_carries_the_records_and_no_word_of_the_chat_on_screen() {
    const MARKER: &str = "pangolin-teapot-marker";
    let name = format!("worker-{MARKER}");
    let net = Net::start(
        Topology::new().host("desk").agent(
            AgentDecl::new(&name, "desk")
                .kind(FakeKind::Claude)
                .cwd(&format!("work-{MARKER}"))
                .branch(&format!("{MARKER}-branch"))
                .steps(vec![
                    Step::Tool(Tool {
                        name: Some("Read".into()),
                        class: ToolClass::Exploration,
                        input: Some(serde_json::json!({
                            "file_path": format!("notes/{MARKER}.txt"),
                        })),
                        outcome: provider_fakes::script::Outcome {
                            output: format!("the file says {MARKER}"),
                            ..Default::default()
                        },
                        wait_for: None,
                    }),
                    text(&format!("turn one {MARKER}")),
                    Step::TurnEnd,
                ])
                .prompt(&format!("go, {MARKER}")),
        ),
    )
    .await
    .unwrap();
    let (runtime, mut host) = open(&net).await;
    let agent = net.agent(&name).unwrap();
    let key = AgentKey {
        host: agent.host_id.as_bytes().to_vec(),
        agent: agent.id.as_bytes().to_vec(),
    };
    let chat = opened(&runtime, &key).await;
    until(&mut host, &chat, "the first turn", |chat| {
        says(chat, "turn one")
    })
    .await;
    let bundle = runtime.dump("report").await.unwrap();
    assert!(bundle.join("manifest.json").is_file());
    assert!(bundle.join("client/fleet/state.txt").is_file());
    assert!(
        bundle
            .join(format!("client/sessions/{}/events", agent.id))
            .is_file(),
        "the record of the chat on screen"
    );
    assert!(bundle.join(format!("agents/{}/record", agent.id)).is_file());
    assert!(bundle.join("core/checkpoint").is_file());
    let forms = [
        MARKER.as_bytes().to_vec(),
        MARKER.to_uppercase().into_bytes(),
        MARKER
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
            .into_bytes(),
    ];
    let mut dirs = vec![bundle.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let bytes = std::fs::read(&path).unwrap();
            for form in &forms {
                assert!(
                    !bytes.windows(form.len()).any(|window| window == form),
                    "{} holds what was written",
                    path.display()
                );
            }
        }
    }
    drop(chat);
    net.shutdown().await.unwrap();
}

/// The host's queue can answer a fleet wake while home is still being
/// built on the main thread, before it has opened: that answer is
/// nothing, but it still takes the changes that woke the host, or no
/// change after them would wake it again.
#[tokio::test(flavor = "multi_thread")]
async fn a_fleet_wake_answered_before_home_opens_leaves_later_ones_coming() {
    let net = Net::start(topology()).await.unwrap();
    let (runtime, mut host) = connect(&net).await;
    host.next(Wake::Fleet).await;
    assert!(runtime.fleet_delta().is_none(), "home has not opened");
    let chat = opened(&runtime, &worker(&net)).await;
    chat.send(&Draft::words("please run it")).await;
    host.next(Wake::Fleet).await;
    assert!(runtime.fleet_delta().is_none(), "home has still not opened");
    runtime.fleet_opening();
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_fleet_wakes_the_host_when_an_agent_moves() {
    let net = Net::start(topology()).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let chat = opened(&runtime, &worker(&net)).await;
    chat.send(&Draft::words("please run it")).await;
    tokio::time::timeout(PATIENCE, async {
        loop {
            host.next(Wake::Fleet).await;
            let moved = runtime.fleet_delta().and_then(|delta| delta.view);
            let needs_you = moved.is_some_and(|view| {
                view.sections
                    .iter()
                    .flat_map(|section| &section.rows)
                    .any(|row| {
                        row.card.agent == worker(&net)
                            && row.card.attention == ui_state::Attention::NeedsYou
                    })
            });
            if needs_you {
                return;
            }
        }
    })
    .await
    .expect("the card turns to needs-you");
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_settings_pick_reaches_the_agent_and_the_frame_shows_it() {
    let net = Net::start(topology()).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let chat = opened(&runtime, &worker(&net)).await;
    // The host's catalogue is fetched once the snapshot names it, and can
    // land after the first turn does.
    until(
        &mut host,
        &chat,
        "the first turn and the catalogue",
        |chat| {
            chat.frame().caught_up
                && says(chat, "turn one")
                && chat.settings().models.iter().any(|model| !model.unlisted)
        },
    )
    .await;
    let view = chat.settings();
    assert!(
        view.models
            .iter()
            .any(|model| model.current && !model.unlisted),
        "the offered model is marked current: {view:?}"
    );
    assert!(view.changeable.effort, "Claude takes an effort pick");
    // Plan is a mode beside the permission.
    let plan = view
        .modes
        .iter()
        .find(|mode| mode.value == "plan")
        .expect("plan is offered");
    assert!(!plan.current && !plan.unlisted);
    let pick = SettingChange::Mode(plan.value.clone());
    assert_eq!(chat.change_setting(&pick).await, ActOutcome::Done);
    until(&mut host, &chat, "the plan mode", |chat| {
        chat.frame()
            .controls
            .mode
            .is_some_and(|mode| mode.value == "plan")
    })
    .await;
    assert!(
        chat.settings()
            .modes
            .iter()
            .any(|mode| { mode.current && SettingChange::Mode(mode.value.clone()) == pick })
    );
    assert_eq!(
        chat.change_setting(&SettingChange::Effort("high".into()))
            .await,
        ActOutcome::Done
    );
    until(&mut host, &chat, "the high effort", |chat| {
        chat.settings()
            .efforts
            .iter()
            .any(|effort| effort.current && effort.value == "high")
    })
    .await;
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_the_agent_names_is_read_off_its_host() {
    let topology = Topology::new().host("desk").agent(
        AgentDecl::new("worker", "desk")
            .kind(FakeKind::Claude)
            .cwd("project")
            .branch("main")
            .steps(vec![text("turn one"), Step::TurnEnd])
            .prompt("go"),
    );
    let net = Net::start(topology).await.unwrap();
    let folder = net.host("desk").unwrap().work.join("project");
    std::fs::create_dir_all(folder.join("notes")).unwrap();
    std::fs::write(folder.join("notes/plan.md"), "one\ntwo\n").unwrap();
    let (runtime, mut host) = open(&net).await;
    let worker = worker(&net);
    let chat = opened(&runtime, &worker).await;
    until(&mut host, &chat, "the first turn", |chat| {
        chat.frame().caught_up && says(chat, "turn one")
    })
    .await;
    let look = runtime.open_files(&worker.host, Some(&worker));
    // A relative path is from the agent's folder.
    let link = ui_view::FileLink::whole("notes/plan.md");
    let page = look.files().read(&link).await.unwrap();
    assert_eq!(page.name, "plan.md");
    assert!(
        matches!(&page.body, ui_view::FileBody::Prose { markdown } if markdown.source == "one\ntwo\n"),
        "{page:?}"
    );
    let none = ui_view::FileLink::whole("notes/none.md");
    let missing = look.files().read(&none).await;
    assert_eq!(missing, Err(ui_view::FilesProblem::Gone));
    net.shutdown().await.unwrap();
}

/// A delete's warning is the agent's host's preview: an agent in a folder
/// of its own takes no workspace with it, and one whose host cannot be
/// asked gets a warning that says so.
#[tokio::test(flavor = "multi_thread")]
async fn a_delete_warning_is_the_hosts_preview() {
    let net = Net::start(topology()).await.unwrap();
    let (runtime, _host) = open(&net).await;
    assert_eq!(
        runtime.delete_warning(&worker(&net)).await,
        None,
        "a folder of its own stays"
    );
    let elsewhere = AgentKey {
        host: vec![7; 16],
        agent: worker(&net).agent,
    };
    assert_eq!(
        runtime.delete_warning(&elsewhere).await,
        Some(ui_state::DeleteWarning::Unknown),
        "a host that cannot be asked"
    );
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_catches_up_after_the_app_returns_to_the_foreground() {
    let net = Net::start(topology()).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let chat = opened(&runtime, &worker(&net)).await;
    until(&mut host, &chat, "the first turn", |chat| {
        chat.frame().caught_up && says(chat, "turn one")
    })
    .await;
    runtime.set_foreground(false);
    runtime.set_foreground(true);
    chat.send(&Draft::words("please run it")).await;
    until(&mut host, &chat, "the ask after the return", |chat| {
        chat.ask_card().is_some()
    })
    .await;
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_agent_starts_from_the_hosts_catalogue_in_a_worktree_of_its_own() {
    let topology = Topology::new().host("desk").agent(
        AgentDecl::new("worker", "desk")
            .kind(FakeKind::Claude)
            .cwd("project")
            .branch("main")
            .steps(vec![text("turn one"), Step::TurnEnd])
            .prompt("go"),
    );
    let net = Net::start(topology).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let desk = net.host("desk").unwrap().host_id.as_bytes().to_vec();
    let catalogue = runtime.host_catalogue(&desk, "claude").await.unwrap();
    assert!(!catalogue.models.is_empty(), "{catalogue:?}");
    let plan = catalogue
        .modes
        .iter()
        .find(|mode| mode.value == "plan")
        .expect("plan is offered");
    tokio::time::timeout(PATIENCE, async {
        loop {
            let signed_in = runtime.hosts().into_iter().any(|host| {
                host.host_id == desk
                    && host
                        .providers
                        .iter()
                        .any(|offer| offer.provider == "claude" && offer.signed_in == Some(true))
            });
            if signed_in {
                return;
            }
            host.next(Wake::Fleet).await;
            runtime.fleet_delta();
        }
    })
    .await
    .expect("the desk says Claude is signed in there");
    // A worktree branches from a commit.
    let folder = net.host("desk").unwrap().work.join("project");
    let committed = std::process::Command::new("git")
        .args(["-c", "user.name=amux", "-c", "user.email=amux@example.com"])
        .args(["commit", "--allow-empty", "--quiet", "-m", "start"])
        .current_dir(&folder)
        .status()
        .unwrap();
    assert!(committed.success());
    let created = started(
        &runtime,
        NewAgent {
            host_id: desk.into(),
            provider: "claude".into(),
            folder: folder.display().to_string(),
            name: "fresh".into(),
            model: None,
            effort: None,
            permission: None,
            mode: Some(plan.value.clone()),
            new_worktree: true,
            first: None,
            files: Vec::new(),
        },
    )
    .await;
    let card = tokio::time::timeout(PATIENCE, async {
        loop {
            if let Some(card) = runtime.fleet_card(&created) {
                return card;
            }
            host.next(Wake::Fleet).await;
            runtime.fleet_delta();
        }
    })
    .await
    .expect("the new agent reaches the fleet");
    assert_eq!(card.name, "fresh");
    assert_ne!(
        std::path::Path::new(&card.folder),
        folder,
        "it works in a worktree of its own"
    );
    net.shutdown().await.unwrap();
}

/// A new agent's first message goes with it: words alone in the create, a
/// picture stored with the agent before the words that carry it are sent.
/// Either way it is the agent's first prompt, and nothing is left behind
/// as its draft.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_agents_first_message_goes_with_it_and_its_picture_is_stored_first() {
    use sha2::Digest as _;
    let topology = Topology::new().host("desk").agent(
        AgentDecl::new("worker", "desk")
            .kind(FakeKind::Claude)
            .steps(vec![text("turn one"), Step::TurnEnd])
            .prompt("go"),
    );
    let net = Net::start(topology).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let desk = net.host("desk").unwrap().host_id.as_bytes().to_vec();
    let folder = net.host("desk").unwrap().work.display().to_string();
    let start = |first: Draft, files: Vec<HeldFile>| NewAgent {
        host_id: desk.clone().into(),
        provider: "claude".into(),
        folder: folder.clone(),
        name: String::new(),
        model: None,
        effort: None,
        permission: None,
        mode: None,
        new_worktree: false,
        first: Some(first),
        files,
    };

    // Started as a client starts one: its chat opens at the press, before
    // the host has made the agent, with the message drawn as sent.
    let agent = runtime.start_agent(start(Draft::words("Say hello"), Vec::new()));
    let chat = opened(&runtime, &agent).await;
    let underway = chat.frame().underway;
    let [prompt] = underway.as_slice() else {
        panic!("the message draws as sent: {underway:?}");
    };
    assert_eq!(prompt.lands, ui_view::Lands::Feed);
    assert_eq!(
        prompt.underway,
        ui_view::Underway::Sending { waiting: false }
    );
    assert!(
        format!("{:?}", prompt.text).contains("Say hello"),
        "{prompt:?}"
    );
    assert_eq!(
        runtime.start_answer(&agent).await,
        Some(StartOutcome::Started {
            agent: agent.clone()
        }),
        "the agent is the one its chat opened on"
    );
    // The agent's own row of the message takes the drawn one's place.
    until(&mut host, &chat, "the first message", |chat| {
        says(chat, "Say hello") && chat.frame().underway.is_empty()
    })
    .await;
    draft_read(&chat).await;
    assert_eq!(chat.kept_draft(), None, "nothing waits in the composer");
    drop(chat);

    let bytes = b"a picture, as far as this test goes".to_vec();
    let shot = wire::BlobRef {
        hash: sha2::Sha256::digest(&bytes).to_vec(),
        name: "shot.png".into(),
        mime: "image/png".into(),
        size: bytes.len() as u64,
    };
    let first = Draft {
        parts: vec![
            DraftPart::Text("What is this? ".into()),
            DraftPart::Attachment(DraftAttachment::Image(shot.clone())),
        ],
    };
    let held = HeldFile {
        hash: shot.hash.clone().into(),
        bytes: bytes.clone(),
    };
    let agent = runtime.start_agent(start(first, vec![held]));
    let chat = opened(&runtime, &agent).await;
    assert_eq!(chat.frame().underway.len(), 1, "the message draws as sent");
    assert_eq!(
        chat.blob(&shot.hash).as_deref(),
        Some(bytes.as_slice()),
        "its picture draws from this device's bytes"
    );
    assert_eq!(
        runtime.start_answer(&agent).await,
        Some(StartOutcome::Started {
            agent: agent.clone()
        })
    );
    until(&mut host, &chat, "the first message", |chat| {
        says(chat, "What is this?") && chat.frame().underway.is_empty()
    })
    .await;
    until(
        &mut host,
        &chat,
        "the picture, stored with the agent",
        |chat| chat.blob(&shot.hash).as_deref() == Some(bytes.as_slice()),
    )
    .await;
    draft_read(&chat).await;
    assert_eq!(chat.kept_draft(), None, "nothing waits in the composer");
    net.shutdown().await.unwrap();
}

/// An agent program the host offers beyond Claude and Codex, here the fake
/// ACP agent every test host is configured with: the host's entry lists it
/// by the name its config gives, with what its agents can do; a new agent
/// of it starts as an ACP agent by its id alone, on its own defaults; and
/// its chat names it as the host does.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_the_host_offers_by_id_starts_and_is_named_as_the_host_names_it() {
    let script = provider_fakes::script::Script {
        steps: vec![text("hello from the fake agent"), Step::TurnEnd],
        acp: provider_fakes::script::AcpAgent {
            name: net_harness::FAKE_ACP_AGENT.into(),
            resume: true,
            image: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let net = Net::start(Topology::new().host_decl(net_harness::HostDecl {
        name: "desk".into(),
        script: Some(script),
        ..net_harness::HostDecl::default()
    }))
    .await
    .unwrap();
    let (runtime, mut host) = open(&net).await;
    let desk = net.host("desk").unwrap().host_id.as_bytes().to_vec();
    let offered = tokio::time::timeout(PATIENCE, async {
        loop {
            let listed = runtime
                .hosts()
                .into_iter()
                .filter(|host| host.host_id == desk)
                .flat_map(|host| host.providers)
                .find(|offer| offer.provider == net_harness::FAKE_ACP_AGENT);
            if let Some(listed) = listed {
                return listed;
            }
            host.next(Wake::Fleet).await;
            runtime.fleet_delta();
        }
    })
    .await
    .expect("the desk lists the fake agent");
    assert_eq!(offered.name, "Fake ACP Agent");
    assert!(offered.capabilities.resumable, "{offered:?}");
    let ids: Vec<_> = runtime
        .hosts()
        .into_iter()
        .filter(|host| host.host_id == desk)
        .flat_map(|host| host.providers)
        .map(|offer| offer.provider)
        .collect();
    assert_eq!(ids, ["claude", "codex", net_harness::FAKE_ACP_AGENT]);

    let created = started(
        &runtime,
        NewAgent {
            host_id: desk.clone().into(),
            provider: net_harness::FAKE_ACP_AGENT.into(),
            folder: net.host("desk").unwrap().work.display().to_string(),
            name: "helper".into(),
            model: None,
            effort: None,
            permission: None,
            mode: None,
            new_worktree: false,
            first: None,
            files: Vec::new(),
        },
    )
    .await;
    let card = tokio::time::timeout(PATIENCE, async {
        loop {
            if let Some(card) = runtime.fleet_card(&created) {
                return card;
            }
            host.next(Wake::Fleet).await;
            runtime.fleet_delta();
        }
    })
    .await
    .expect("the new agent reaches the fleet");
    assert_eq!(card.kind, wire::Kind::Acp);
    let chat = opened(&runtime, &created).await;
    until(&mut host, &chat, "the agent named and ready", |chat| {
        let frame = chat.frame();
        frame.caught_up && matches!(frame.phase, PhaseView::Idle)
    })
    .await;
    let frame = chat.frame();
    assert_eq!(frame.provider.provider, net_harness::FAKE_ACP_AGENT);
    assert_eq!(frame.provider.name, "Fake ACP Agent");
    assert!(frame.capabilities.resumable, "{:?}", frame.capabilities);

    // What it does not take is refused before anything is stored, in words
    // naming the file and the agent, as is anything over the hosts' limit.
    assert!(!frame.capabilities.images, "{:?}", frame.capabilities);
    assert_eq!(
        chat.attachment_refusal("shot.png", "image/png", 16)
            .as_deref(),
        Some("shot.png is not attached: Fake ACP Agent can’t take images.")
    );
    let over = wire::ATTACHMENT_SIZE_LIMIT as u64 + 1;
    assert_eq!(
        chat.attachment_refusal("huge.log", "text/plain", over)
            .as_deref(),
        Some("huge.log is not attached because it is over the 64 MB limit for attachments.")
    );
    assert_eq!(chat.attachment_refusal("notes.txt", "text/plain", 16), None);
    // A picture no provider reads as one goes as a file, which it takes.
    assert_eq!(
        chat.attachment_refusal("logo.svg", "image/svg+xml", 16),
        None
    );

    // A prompt carrying a picture all the same is refused at once, and says
    // why in the same words, so the draft that comes back says so.
    let picture = Draft {
        parts: vec![
            DraftPart::Text("What is this?".into()),
            DraftPart::Attachment(DraftAttachment::Image(wire::BlobRef {
                hash: vec![7; 32],
                name: "shot.png".into(),
                mime: "image/png".into(),
                size: 16,
            })),
        ],
    };
    let sent = chat.send(&picture).await;
    let cannot = Refusal {
        reason: ui_state::RefusalReason::Unsupported,
        detail: Some("Fake ACP Agent can’t take images".into()),
    };
    assert_eq!(sent.state, InputState::Rejected(cannot.clone()));
    let refused = chat.frame().refused;
    assert!(
        refused
            .iter()
            .any(|refused| refused.input_id == sent.input_id && refused.reason == cannot),
        "{refused:?}"
    );
    chat.discard(&sent.input_id);

    net.shutdown().await.unwrap();
}

/// A node reached over a connection that loses the answer to a create: the
/// caller hears so at once, and the host acts on the create once `land`
/// says it got there.
#[derive(Clone)]
struct LosingCreates<S> {
    node: S,
    land: Arc<tokio::sync::watch::Sender<bool>>,
}

type Request = tonic::codegen::http::Request<tonic::body::Body>;

impl<S> tonic::codegen::Service<Request> for LosingCreates<S>
where
    S: tonic::codegen::Service<
            Request,
            Response = tonic::codegen::http::Response<tonic::body::Body>,
        > + Clone
        + Send
        + 'static,
    S::Future: Send,
    S::Error: Send,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = tonic::codegen::BoxFuture<S::Response, S::Error>;

    fn poll_ready(
        &mut self,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), S::Error>> {
        self.node.poll_ready(context)
    }

    fn call(&mut self, request: Request) -> Self::Future {
        let mut node = self.node.clone();
        if !request.uri().path().ends_with("/CreateAgent") {
            return Box::pin(node.call(request));
        }
        let mut land = self.land.subscribe();
        tokio::spawn(async move {
            if land.wait_for(|land| *land).await.is_ok() {
                let _ = node.call(request).await;
            }
        });
        let lost = RpcError::Refused(wire::Error::new(
            wire::ErrorCode::Aborted,
            "the link to desk failed",
        ));
        Box::pin(async move { Ok(lost.into_status().into_http()) })
    }
}

/// A start whose answer was lost is not handed back to be started again:
/// its chat keeps the message and says it is not known whether the agent
/// started, and carries on once the host turns out to have made it.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_whose_answer_was_lost_stays_in_its_chat_and_carries_on() {
    let net = Net::start(Topology::new().host("desk")).await.unwrap();
    let land = Arc::new(tokio::sync::watch::Sender::new(false));
    let losing = LosingCreates {
        node: net.entrance("desk").unwrap(),
        land: land.clone(),
    };
    let node = client::Client::in_memory(losing, client::Surface::Ios);
    let (runtime, mut host) = connect_by(&net, node).await;
    runtime.fleet_opening();
    let desk = net.host("desk").unwrap();
    let key = runtime.start_agent(NewAgent {
        host_id: desk.host_id.as_bytes().to_vec().into(),
        provider: "claude".into(),
        folder: desk.work.display().to_string(),
        name: String::new(),
        model: None,
        effort: None,
        permission: None,
        mode: None,
        new_worktree: false,
        first: Some(Draft::words("Say hello")),
        files: Vec::new(),
    });
    let chat = opened(&runtime, &key).await;
    assert_eq!(
        runtime.start_answer(&key).await,
        Some(StartOutcome::Started { agent: key.clone() }),
        "nothing comes back to be started again"
    );
    until(&mut host, &chat, "the chat to say so", |chat| {
        chat.frame().start_unknown
    })
    .await;
    assert!(chat.frame().ended.is_none());
    assert!(format!("{:?}", chat.frame().underway).contains("Say hello"));

    land.send_replace(true);
    until(&mut host, &chat, "the message, landed", |chat| {
        says(chat, "Say hello") && chat.frame().underway.is_empty()
    })
    .await;
    assert!(!chat.frame().start_unknown);
    net.shutdown().await.unwrap();
}

/// Two agents started before the host has answered either: each chat
/// opens at its press with its own message, and each start is answered
/// for itself. The one the host refuses (a program it does not offer)
/// ends its chat and hands back what was asked for, message and choices,
/// with why; the other starts, its message landing in its own chat.
#[tokio::test(flavor = "multi_thread")]
async fn two_starts_under_way_are_answered_each_for_itself() {
    let topology = Topology::new().host("desk").agent(
        AgentDecl::new("worker", "desk")
            .kind(FakeKind::Claude)
            .steps(vec![text("turn one"), Step::TurnEnd])
            .prompt("go"),
    );
    let net = Net::start(topology).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let desk = net.host("desk").unwrap().host_id.as_bytes().to_vec();
    let start = |provider: &str, words: &str| NewAgent {
        host_id: desk.clone().into(),
        provider: provider.into(),
        folder: net.host("desk").unwrap().work.display().to_string(),
        name: String::new(),
        model: Some("a model".into()),
        effort: None,
        permission: None,
        mode: None,
        new_worktree: false,
        first: Some(Draft::words(words)),
        files: Vec::new(),
    };
    let refused_ask = start("nobody", "First, refused");
    let refused = runtime.start_agent(refused_ask.clone());
    let made = runtime.start_agent(start("claude", "Second, made"));
    assert_ne!(refused, made);
    let refused_chat = opened(&runtime, &refused).await;
    let made_chat = opened(&runtime, &made).await;
    let drawn = |chat: &Chat| format!("{:?}", chat.frame().underway);
    assert!(drawn(&refused_chat).contains("First, refused"));
    assert!(drawn(&made_chat).contains("Second, made"));

    // Asked for in the other order, each answers for its own agent.
    let StartOutcome::Started { agent } = runtime.start_answer(&made).await.unwrap() else {
        panic!("the second agent starts");
    };
    assert_eq!(agent, made);
    let Some(StartOutcome::Refused {
        agent,
        reason,
        asked,
    }) = runtime.start_answer(&refused).await
    else {
        panic!("the first agent is refused");
    };
    assert_eq!(agent, refused);
    assert!(!reason.is_empty());
    assert_eq!(asked, refused_ask, "what was asked for comes back whole");
    assert!(
        refused_chat.frame().ended.is_some(),
        "the refused agent's chat ends"
    );
    assert_eq!(runtime.start_answer(&refused).await, None, "answered once");
    until(
        &mut host,
        &made_chat,
        "the second message, landed",
        |chat| says(chat, "Second, made") && chat.frame().underway.is_empty(),
    )
    .await;
    assert!(!says(&made_chat, "First, refused"));
    net.shutdown().await.unwrap();
}

/// Two subagents the agent starts together: the chat's two calls fold into
/// one row, and how the subagents stand reaches the host from the fleet,
/// as running and then finished, though no row changes when it does. The
/// subagents hold on a gate, and the turn starts once the chat is open, so
/// the chat hands over running before they can finish.
#[tokio::test(flavor = "multi_thread")]
async fn a_chat_hands_over_how_the_subagents_its_rows_open_stand() {
    use provider_fakes::script::Subagent;
    let subagent = |task: &str| Subagent {
        task: task.into(),
        nickname: None,
        await_read: false,
        background: false,
        steps: vec![
            Step::WaitFor {
                path: "report".into(),
            },
            text(&task.to_uppercase()),
        ],
    };
    let net = Net::start(
        Topology::new().host("desk").agent(
            AgentDecl::new("worker", "desk")
                .kind(FakeKind::Claude)
                .steps(vec![
                    Step::Subagents {
                        agents: vec![subagent("red"), subagent("blue")],
                    },
                    // The turn stays open: a finished turn folds its calls
                    // away under its line.
                    Step::WaitFor {
                        path: "wrap up".into(),
                    },
                    text("both reported"),
                    Step::TurnEnd,
                ]),
        ),
    )
    .await
    .unwrap();
    let (runtime, mut host) = open(&net).await;
    let chat = opened(&runtime, &worker(&net)).await;
    net.send("worker", "delegate").await.unwrap();
    let wake = Wake::Chat(chat.id());
    // The group's state from each delta that carries one, until `done`.
    let mut until_group = async |what: &str, done: &dyn Fn(&ui_view::GroupState) -> bool| {
        tokio::time::timeout(PATIENCE, async {
            loop {
                host.next(wake).await;
                let Some(agents) = chat.delta().and_then(|delta| delta.agents) else {
                    continue;
                };
                let Some(group) = agents.groups.first() else {
                    continue;
                };
                assert_eq!(group.state.agents, 2, "{agents:?}");
                if done(&group.state) {
                    return;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the group never read {what}"));
    };
    until_group("running", &|state| state.running > 0).await;
    net.open_gate("report").unwrap();
    until_group("finished", &|state| state.finished == 2).await;
    let calls: Vec<_> = chat
        .feed()
        .rows
        .into_iter()
        .filter(|row| row.opens.is_some())
        .collect();
    // A folded group draws its first call only.
    assert_eq!(calls.len(), 1);
    // Each call's agent is a fleet row under the worker, which a tap opens.
    for call in &calls {
        let card = runtime
            .fleet_card(&chat.agents().agents[0].agent)
            .expect("the subagent is in the fleet");
        assert!(card.native);
        assert!(call.group.as_ref().is_some_and(|group| !group.open));
    }
    chat.toggle_group(&calls[0].id);
    host.next(wake).await;
    let delta = chat.delta().expect("opening the group moves its rows");
    assert_eq!(
        chat.feed()
            .rows
            .iter()
            .filter(|row| row.opens.is_some())
            .count(),
        2,
        "an open group draws every call"
    );
    assert!(
        delta
            .rows
            .iter()
            .filter(|row| row.opens.is_some())
            .all(|row| row.group.as_ref().is_some_and(|group| group.open)),
        "{:?}",
        delta.rows
    );
    net.shutdown().await.unwrap();
}

/// The review page through a chat whose agent works in no repository: the
/// page comes with the chat's deltas and says so, and neither an edit nor a
/// send with the review reaches the agent.
#[tokio::test(flavor = "multi_thread")]
async fn a_review_page_outside_a_repository_says_so_and_sends_nothing() {
    let net = Net::start(topology()).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let chat = opened(&runtime, &worker(&net)).await;
    until(&mut host, &chat, "the first turn to end", |chat| {
        ended(chat)
    })
    .await;
    host.settle(&chat);
    assert_eq!(chat.frame().review_chip, None, "the row has no review");

    assert_eq!(
        chat.open_review(None, false).await,
        ReviewOutcome::Unavailable
    );
    let page = tokio::time::timeout(PATIENCE, async {
        loop {
            if let Some(page) = host.turn(&chat).await.and_then(|delta| delta.review) {
                return page;
            }
        }
    })
    .await
    .expect("a delta carries the page");
    assert_eq!(page.banners, vec![ReviewBanner::NotARepository], "{page:?}");
    assert!(page.header.is_none() && page.rows.is_empty() && !page.opening);
    let open = chat.review_page().expect("the page is open");
    assert_eq!(open.anchor(0, 0), None, "no row to comment on");
    let comment = ReviewChange::Comment {
        anchor: ui_view::ReviewAnchor {
            commit: "4f2a".into(),
            path: "notes.md".into(),
            start: 1,
            end: 1,
        },
        text: "Nowhere to keep this.".into(),
    };
    assert!(matches!(
        chat.edit_review(vec![comment]).await,
        ReviewOutcome::Failed(_)
    ));

    let keys = chat.keys();
    let refused = chat.send_with_review(&Draft::words("see the review")).await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(chat.frame().underway.is_empty(), "nothing was sent");
    assert_eq!(chat.keys(), keys);

    chat.close_review();
    assert!(chat.review_page().is_none());
    assert!(
        chat.opening().review.is_none(),
        "a closed page is not handed over"
    );
    drop(open);
    drop(chat);
    net.shutdown().await.unwrap();
}

/// A review page left open beside the chat: the comment sent from it stops
/// being a draft there once the agent takes the message.
#[tokio::test(flavor = "multi_thread")]
async fn an_open_review_page_shows_its_round_was_sent() {
    let topology = Topology::new().host("desk").agent(
        AgentDecl::new("worker", "desk")
            .kind(FakeKind::Claude)
            .cwd("project")
            .branch("main")
            .steps(vec![
                text("turn one"),
                Step::TurnEnd,
                text("looked at it"),
                Step::TurnEnd,
            ])
            .prompt("go"),
    );
    let net = Net::start(topology).await.unwrap();
    let folder = net.host("desk").unwrap().work.join("project");
    let (runtime, mut host) = open(&net).await;
    let chat = opened(&runtime, &worker(&net)).await;
    until(&mut host, &chat, "the first turn to end", |chat| {
        ended(chat)
    })
    .await;
    std::fs::write(folder.join("notes.md"), "one\ntwo\n").unwrap();
    assert_eq!(chat.open_review(None, false).await, ReviewOutcome::Done);
    let page = chat.review_page().expect("the page is open");
    let snapshot = page.page().header.expect("a summary").snapshot;
    let comment = ReviewChange::Comment {
        anchor: ui_view::ReviewAnchor {
            commit: snapshot,
            path: "notes.md".into(),
            start: 1,
            end: 1,
        },
        text: "Say one what?".into(),
    };
    assert_eq!(chat.edit_review(vec![comment]).await, ReviewOutcome::Done);
    let states = |page: &ui_view::ReviewPage| -> Vec<ui_view::ReviewCommentState> {
        (page.rows.iter())
            .filter_map(|row| match &row.of {
                ui_view::ReviewRowOf::Comment(comment) => Some(comment.state),
                _ => None,
            })
            .collect()
    };
    assert_eq!(states(&page.page()), [ui_view::ReviewCommentState::Draft]);

    chat.send_with_review(&Draft::words("one question"))
        .await
        .unwrap();
    until(&mut host, &chat, "the comment sent", |_| {
        states(&page.page()) == [ui_view::ReviewCommentState::Sent { round: 1 }]
    })
    .await;
    net.shutdown().await.unwrap();
}

// --- the feed --------------------------------------------------------------

fn explore() -> Step {
    Step::Tool(Tool {
        name: None,
        class: ToolClass::Exploration,
        input: None,
        outcome: Default::default(),
        wait_for: None,
    })
}

/// A worker whose first turn works (a message, two steps) before its
/// answer, and whose second, on the next prompt, runs a step and answers.
fn working() -> Topology {
    Topology::new().host("desk").agent(
        AgentDecl::new("worker", "desk")
            .kind(FakeKind::Claude)
            .steps(vec![
                text("looking around"),
                explore(),
                explore(),
                text("turn one answer"),
                Step::TurnEnd,
                explore(),
                text("turn two answer"),
                Step::TurnEnd,
            ])
            .prompt("go"),
    )
}

/// The keys a host holds after applying `moved` to `held`.
fn moved_keys(held: &mut Vec<String>, moved: KeysMoved) {
    match moved {
        KeysMoved::Reload(keys) => *held = keys,
        KeysMoved::Splices(splices) => {
            for splice in splices {
                let at = splice.after.map_or(0, |after| {
                    held.iter().position(|key| *key == after).unwrap() + 1
                });
                let mut end = at;
                while end < held.len() && splice.removed.contains(&held[end]) {
                    end += 1;
                }
                assert_eq!(end - at, splice.removed.len(), "removes what it names");
                held.splice(at..end, splice.inserted);
            }
        }
    }
}

/// A chat the host opened, with the row ids it holds.
async fn opened_feed(runtime: &AppRuntime, agent: &AgentKey) -> (Arc<Chat>, Vec<String>) {
    let chat = runtime.open_chat(agent).await.unwrap();
    let mut held = Vec::new();
    moved_keys(
        &mut held,
        chat.opening().keys.expect("an opening hands the feed over"),
    );
    (chat, held)
}

/// Takes deltas until `check` holds over the keys the host holds, each
/// delta's rows those of keys the host holds after it; returns the deltas.
async fn feed_until(
    host: &mut Host,
    chat: &Chat,
    held: &mut Vec<String>,
    what: &str,
    check: impl Fn(&Chat, &[String]) -> bool,
) -> Vec<ChatDelta> {
    let mut deltas = Vec::new();
    let found = tokio::time::timeout(PATIENCE, async {
        loop {
            if check(chat, held) {
                return;
            }
            if let Some(delta) = host.turn(chat).await {
                if let Some(moved) = delta.keys.clone() {
                    moved_keys(held, moved);
                }
                for row in &delta.rows {
                    assert!(held.contains(&row.id), "a row the host does not hold");
                }
                deltas.push(delta);
            }
        }
    })
    .await;
    assert!(found.is_ok(), "never saw {what}: {held:?}");
    deltas
}

fn turn_lines(chat: &Chat) -> Vec<ui_view::TurnLine> {
    chat.feed()
        .rows
        .into_iter()
        .filter_map(|row| match row.kind {
            RowKind::TurnLine(line) => Some(line),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_feed_chat_sends_a_splice_when_a_turn_opens() {
    let net = Net::start(working()).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let (chat, mut held) = opened_feed(&runtime, &worker(&net)).await;
    feed_until(
        &mut host,
        &chat,
        &mut held,
        "the first turn folded",
        |chat, held| {
            chat.frame().caught_up && turn_lines(chat).len() == 1 && held == chat.keys().as_slice()
        },
    )
    .await;
    let line = ui_view::turn_line_id(turn_lines(&chat)[0].turn);
    let folded = held.clone();
    assert!(
        !says(&chat, "looking around"),
        "a folded turn draws none of its work: {folded:?}"
    );

    chat.toggle_turn_id(turn_lines(&chat)[0].turn);
    let deltas = feed_until(
        &mut host,
        &chat,
        &mut held,
        "the turn's work",
        |chat, held| says(chat, "looking around") && held == chat.keys().as_slice(),
    )
    .await;
    // The work went in under the line, as splices after it, each new row
    // handed over with it; the line itself read open.
    let inserted: Vec<String> = deltas
        .iter()
        .filter_map(|delta| match &delta.keys {
            Some(KeysMoved::Splices(splices)) => Some(splices.clone()),
            _ => None,
        })
        .flatten()
        .inspect(|splice| assert!(splice.removed.is_empty(), "{splice:?}"))
        .flat_map(|splice| splice.inserted)
        .collect();
    assert!(!inserted.is_empty());
    let at = held.iter().position(|key| *key == line).unwrap();
    assert_eq!(&held[at + 1..at + 1 + inserted.len()], inserted.as_slice());
    assert!(turn_lines(&chat)[0].open);
    for key in &inserted {
        assert!(
            deltas
                .iter()
                .any(|delta| delta.rows.iter().any(|row| &row.id == key)),
            "no row came with {key}"
        );
    }

    // Closed, the work leaves the feed as one splice.
    chat.toggle_turn_id(turn_lines(&chat)[0].turn);
    feed_until(
        &mut host,
        &chat,
        &mut held,
        "the turn folded again",
        |_, held| held == folded.as_slice(),
    )
    .await;
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_feed_chat_sends_a_splice_when_the_running_turn_folds() {
    let net = Net::start(working()).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let (chat, mut held) = opened_feed(&runtime, &worker(&net)).await;
    feed_until(
        &mut host,
        &chat,
        &mut held,
        "the first turn folded",
        |chat, _| {
            chat.frame().caught_up
                && matches!(chat.frame().phase, PhaseView::Idle)
                && turn_lines(chat).len() == 1
        },
    )
    .await;
    host.settle(&chat);
    held = chat.keys();

    let before = held.clone();
    chat.send(&Draft::words("again")).await;
    let deltas = feed_until(
        &mut host,
        &chat,
        &mut held,
        "the second turn folded",
        |chat, held| turn_lines(chat).len() == 2 && held == chat.keys().as_slice(),
    )
    .await;
    let second = ui_view::turn_line_id(turn_lines(&chat)[1].turn);
    // Deltas coalesce: the host may have taken the running turn's work and
    // then its end, or the whole turn at once, when its turn came late.
    // Either way the feed moved only by splices, one put the line in, and
    // that splice took out whatever of the running turn the host still held
    // (its step), in the middle of the feed: between prompt and answer.
    let splices: Vec<_> = deltas
        .iter()
        .flat_map(|delta| match &delta.keys {
            Some(KeysMoved::Splices(splices)) => splices.clone(),
            Some(moved) => panic!("a feed moves by splices: {moved:?}"),
            None => Vec::new(),
        })
        .collect();
    let mut replayed = before;
    let mut folding = None;
    for splice in splices {
        if splice.inserted.contains(&second) {
            folding = Some((replayed.clone(), splice.clone()));
        }
        moved_keys(&mut replayed, KeysMoved::Splices(vec![splice]));
    }
    let (running, folding) = folding.expect("a splice puts the line in");
    for key in running.iter().filter(|key| !held.contains(key)) {
        assert!(folding.removed.contains(key), "{key} stayed: {folding:?}");
    }
    let at = held.iter().position(|key| *key == second).unwrap();
    assert!(
        says_row(&chat, &held[at + 1], "turn two answer"),
        "the answer stays below the line: {held:?}"
    );
    net.shutdown().await.unwrap();
}

/// The running turn ending while the reader is in history stays open, so
/// what they read does not fold away under them: the second turn's answer
/// is in, the reader scrolls back, and only then does the turn end.
#[tokio::test(flavor = "multi_thread")]
async fn a_feed_chat_keeps_the_running_turn_open_when_it_ends_in_history() {
    let net = Net::start(
        Topology::new().host("desk").agent(
            AgentDecl::new("worker", "desk")
                .kind(FakeKind::Claude)
                .steps(vec![
                    text("turn one answer"),
                    Step::TurnEnd,
                    explore(),
                    text("turn two answer"),
                    Step::WaitFor { path: "end".into() },
                    Step::TurnEnd,
                ])
                .prompt("go"),
        ),
    )
    .await
    .unwrap();
    let (runtime, mut host) = open(&net).await;
    let (chat, mut held) = opened_feed(&runtime, &worker(&net)).await;
    feed_until(
        &mut host,
        &chat,
        &mut held,
        "the first turn folded",
        |chat, _| {
            chat.frame().caught_up
                && matches!(chat.frame().phase, PhaseView::Idle)
                && turn_lines(chat).len() == 1
        },
    )
    .await;
    chat.send(&Draft::words("again")).await;
    feed_until(
        &mut host,
        &chat,
        &mut held,
        "the second turn's answer",
        |chat, held| says(chat, "turn two answer") && held == chat.keys().as_slice(),
    )
    .await;

    chat.follow(false);
    net.open_gate("end").unwrap();
    feed_until(
        &mut host,
        &chat,
        &mut held,
        "the second turn ended open",
        |chat, held| {
            turn_lines(chat).len() == 2
                && turn_lines(chat)[1].open
                && held == chat.keys().as_slice()
        },
    )
    .await;
    assert!(says(&chat, "turn two answer"));
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_feed_chat_holds_its_open_turns_across_a_reconnect() {
    let net = Net::start(working()).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let (chat, mut held) = opened_feed(&runtime, &worker(&net)).await;
    feed_until(
        &mut host,
        &chat,
        &mut held,
        "the first turn folded",
        |chat, _| chat.frame().caught_up && turn_lines(chat).len() == 1,
    )
    .await;
    let turn = turn_lines(&chat)[0].turn;
    chat.toggle_turn_id(turn);
    feed_until(&mut host, &chat, &mut held, "the turn's work", |chat, _| {
        says(chat, "looking around")
    })
    .await;

    runtime.set_foreground(false);
    runtime.set_foreground(true);
    feed_until(
        &mut host,
        &chat,
        &mut held,
        "caught up again",
        |chat, held| chat.frame().caught_up && held == chat.keys().as_slice(),
    )
    .await;
    assert!(chat.fold_state().turns.contains(&turn));
    assert!(turn_lines(&chat)[0].open);
    assert!(says(&chat, "looking around"), "{held:?}");
    net.shutdown().await.unwrap();
}

fn says_row(chat: &Chat, key: &str, wanted: &str) -> bool {
    chat.rows_for(&[key.to_owned()])
        .iter()
        .any(|row| format!("{:?}", row.kind).contains(wanted))
}

/// What the app holds of the terminal open on a chat, from its deltas.
#[derive(Default)]
struct Drawn {
    header: Option<app_runtime::values::TerminalHeader>,
    lines: Vec<app_runtime::values::TerminalLine>,
    terminals: Option<app_runtime::values::TerminalListView>,
    /// What was typed last was dropped.
    unsent: bool,
}

impl Drawn {
    fn take(&mut self, delta: ChatDelta) {
        self.unsent = delta.terminal_unsent.unwrap_or(self.unsent);
        if let Some(list) = delta.terminals {
            self.terminals = Some(list);
        }
        let Some(terminal) = delta.terminal else {
            return;
        };
        if terminal.full || self.lines.len() != terminal.header.rows as usize {
            self.lines = vec![Default::default(); terminal.header.rows as usize];
        }
        for at in terminal.lines {
            if let Some(line) = self.lines.get_mut(at.index as usize) {
                *line = at.line;
            }
        }
        self.header = Some(terminal.header);
    }

    fn text(&self) -> Vec<String> {
        self.lines
            .iter()
            .map(|line| {
                let mut text = String::new();
                for span in &line.spans {
                    while text.chars().count() < span.column as usize {
                        text.push(' ');
                    }
                    text.push_str(&span.text);
                }
                text.trim_end().to_owned()
            })
            .collect()
    }
}

/// Takes the chat's deltas until `check` holds of what the app draws.
async fn drawn_until(
    host: &mut Host,
    chat: &Chat,
    drawn: &mut Drawn,
    what: &str,
    check: impl Fn(&Drawn) -> bool,
) {
    let wake = Wake::Chat(chat.id());
    let found = tokio::time::timeout(PATIENCE, async {
        loop {
            if check(drawn) {
                return;
            }
            host.next(wake).await;
            while let Some(delta) = chat.delta() {
                drawn.take(delta);
            }
        }
    })
    .await;
    assert!(
        found.is_ok(),
        "never saw {what}; the screen:\n{}",
        drawn.text().join("\n")
    );
}

/// A terminal opened on a chat moves in the chat's deltas: the workspace's
/// list shows it, its screen arrives, typing reaches its shell, and a
/// command captured comes back as an attachment for the composer that
/// keeps the terminal's card. Closing it on purpose at its prompt ends it,
/// and so does ⌃D.
#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_opens_on_a_chat_and_a_command_goes_to_the_composer() {
    use app_runtime::values::{
        TerminalCaptureOf, TerminalKeyPress, TerminalOutcome, TerminalRunState,
    };
    let topology = Topology::new()
        .host_decl(net_harness::HostDecl {
            name: "desk".to_owned(),
            experiments: vec!["terminals".to_owned()],
            ..net_harness::HostDecl::default()
        })
        .agent(
            AgentDecl::new("worker", "desk")
                .kind(FakeKind::Claude)
                .steps(vec![text("hello"), Step::TurnEnd])
                .prompt("go"),
        );
    let net = Net::start(topology).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let chat = opened(&runtime, &worker(&net)).await;
    let mut drawn = Drawn::default();
    chat.follow_terminals();
    drawn_until(&mut host, &chat, &mut drawn, "the empty list", |drawn| {
        drawn
            .terminals
            .as_ref()
            .is_some_and(|list| list.offered && list.terminals.is_empty())
    })
    .await;

    let opened = chat.open_terminal(None, false, 80, 24, true).await;
    assert!(
        matches!(opened, TerminalOutcome::Opened { .. }),
        "{opened:?}"
    );
    drawn_until(
        &mut host,
        &chat,
        &mut drawn,
        "the shell's prompt",
        |drawn| {
            drawn.header.as_ref().is_some_and(|header| {
                header.connected
                    && header.sized_here
                    && header.item.state == TerminalRunState::Prompt
            })
        },
    )
    .await;
    assert_eq!(
        drawn.terminals.as_ref().map(|list| list.terminals.len()),
        Some(1),
        "the list shows the new terminal"
    );

    let terminal = chat.terminal().expect("a terminal open on the chat");
    terminal.press(TerminalKeyPress::Text {
        text: "echo hello-$((6*7))\r".to_owned(),
    });
    drawn_until(
        &mut host,
        &chat,
        &mut drawn,
        "the command's mark",
        |drawn| {
            drawn.text().iter().any(|line| line == "hello-42")
                && drawn.lines.iter().any(|line| {
                    line.mark.as_ref().is_some_and(|mark| {
                        mark.command == "echo hello-$((6*7))" && mark.exit_code == Some(0)
                    })
                })
        },
    )
    .await;
    let row = drawn
        .lines
        .iter()
        .find_map(|line| line.mark.as_ref().filter(|mark| mark.exit_code == Some(0)))
        .unwrap()
        .row;

    let captured = terminal.capture(TerminalCaptureOf::Command { row }).await;
    let TerminalOutcome::Captured {
        attachment: DraftAttachment::Terminal(capture),
    } = captured
    else {
        panic!("not a terminal's capture: {captured:?}");
    };
    assert_eq!(capture.command, "echo hello-$((6*7))");
    assert_eq!(capture.exit_code, Some(0));
    let text = capture.text.clone().expect("short output travels inline");
    assert!(text.contains("hello-42"), "{text}");
    // Sent, it is a text attachment the agent reads, carrying the card.
    let sent = DraftAttachment::Terminal(capture.clone()).to_wire();
    assert!(
        wire::experimental::TERMINAL_CAPTURE
            .get(&sent.experimental)
            .is_some()
    );
    assert_eq!(
        DraftAttachment::from_wire(&sent),
        Some(DraftAttachment::Terminal(capture))
    );

    chat.close_terminal(true);
    drawn_until(
        &mut host,
        &chat,
        &mut drawn,
        "the terminal ended",
        |drawn| {
            drawn
                .terminals
                .as_ref()
                .is_some_and(|list| list.terminals.is_empty())
        },
    )
    .await;

    // ⌃D ends a shell whatever its last command answered, and says the view
    // closes with it.
    let opened = chat.open_terminal(None, true, 80, 24, true).await;
    assert!(
        matches!(opened, TerminalOutcome::Opened { .. }),
        "{opened:?}"
    );
    chat.press_terminal(TerminalKeyPress::Text {
        text: "false\r".to_owned(),
    });
    drawn_until(&mut host, &chat, &mut drawn, "the failure", |drawn| {
        drawn.header.as_ref().is_some_and(|header| {
            header.item.state == TerminalRunState::Prompt && header.item.exit_code == Some(1)
        })
    })
    .await;
    assert!(!drawn.header.as_ref().unwrap().finished);
    // PowerShell takes ⌃D as a character typed, and ends at `exit`.
    let leave = if cfg!(windows) { "exit 1\r" } else { "\u{4}" };
    chat.press_terminal(TerminalKeyPress::Text {
        text: leave.to_owned(),
    });
    drawn_until(
        &mut host,
        &chat,
        &mut drawn,
        "the shell finished",
        |drawn| {
            drawn
                .header
                .as_ref()
                .is_some_and(|header| header.finished && header.exit_code == Some(1))
        },
    )
    .await;
    net.shutdown().await.unwrap();
}

/// Opening takes a moment, and what happens meanwhile counts: what is typed,
/// pasted and pressed on the phone's key row reaches the new shell, in
/// order, a size taken is the one it gets, and a terminal
/// left before it opened is never shown nor held at this view's size.
/// Copying a long command's output gives all of it, history never scrolled
/// to included. The tab of a terminal left for another tab still ends it.
#[tokio::test(flavor = "multi_thread")]
async fn an_opening_terminal_takes_keys_and_a_copy_is_whole() {
    use app_runtime::values::{
        TerminalCopyOf, TerminalKeyPress, TerminalOutcome, TerminalPoint, TerminalRowKey,
        TerminalRunState, TerminalSelection,
    };
    let topology = Topology::new()
        .host_decl(net_harness::HostDecl {
            name: "desk".to_owned(),
            experiments: vec!["terminals".to_owned()],
            ..net_harness::HostDecl::default()
        })
        .agent(
            AgentDecl::new("worker", "desk")
                .kind(FakeKind::Claude)
                .steps(vec![text("hello"), Step::TurnEnd])
                .prompt("go"),
        );
    let net = Net::start(topology).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let chat = opened(&runtime, &worker(&net)).await;
    let mut drawn = Drawn::default();
    chat.follow_terminals();
    let typed = |text: &str| TerminalKeyPress::Text {
        text: text.to_owned(),
    };

    chat.expect_terminal();
    chat.press_terminal(typed("seq "));
    let (opened, ()) = tokio::join!(chat.open_terminal(None, true, 80, 24, true), async {
        chat.paste_terminal("1 00".to_owned());
        chat.terminal_row_key(TerminalRowKey::Left);
        chat.terminal_row_key(TerminalRowKey::Left);
        chat.press_terminal(typed("9"));
        chat.resize_terminal(90, 30);
    });
    assert!(
        matches!(opened, TerminalOutcome::Opened { .. }),
        "{opened:?}"
    );
    chat.press_terminal(typed("\r"));
    drawn_until(
        &mut host,
        &chat,
        &mut drawn,
        "the count typed before the shell was there",
        |drawn| {
            drawn.text().iter().any(|line| line == "900")
                && drawn.header.as_ref().is_some_and(|header| {
                    (header.cols, header.rows) == (90, 30)
                        && header.item.state == TerminalRunState::Prompt
                })
        },
    )
    .await;

    // The count started far above the screen, on the first row marked.
    let terminal = chat.terminal().expect("a terminal open on the chat");
    let count: String = (1..=900).map(|n| format!("{n}\n")).collect();
    let mut row = None;
    let found = tokio::time::timeout(PATIENCE, async {
        while row.is_none() {
            row = terminal
                .history(0, 40)
                .iter()
                .find_map(|line| line.line.mark.as_ref().map(|mark| mark.row));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(found.is_ok(), "the command's mark never came");
    assert_eq!(
        terminal
            .copy(TerminalCopyOf::Output { row: row.unwrap() })
            .await,
        TerminalOutcome::Copied {
            text: count.trim_end().to_owned()
        }
    );
    let header = drawn.header.clone().unwrap();
    let whole = terminal
        .copy(TerminalCopyOf::Selection {
            selection: TerminalSelection {
                start: TerminalPoint { row: 0, column: 0 },
                end: TerminalPoint {
                    row: header.scrollback + u64::from(header.rows) - 1,
                    column: header.cols - 1,
                },
            },
        })
        .await;
    let TerminalOutcome::Copied { text: whole } = whole else {
        panic!("not copied: {whole:?}");
    };
    assert!(whole.contains(count.trim_end()), "{whole}");

    // Left for another tab it runs on; its own tab closed then ends it.
    let left = terminal.id().to_owned();
    drop(terminal);
    chat.close_terminal(false);
    drawn_until(&mut host, &chat, &mut drawn, "nobody viewing it", |drawn| {
        drawn
            .terminals
            .as_ref()
            .is_some_and(|list| list.terminals.len() == 1 && list.terminals[0].views == 0)
    })
    .await;
    chat.close_left_terminal(left);
    drawn_until(&mut host, &chat, &mut drawn, "it ended", |drawn| {
        drawn
            .terminals
            .as_ref()
            .is_some_and(|list| list.terminals.is_empty())
    })
    .await;

    // Left before it opened, a new one is there but not shown or held.
    let (opened, ()) = tokio::join!(chat.open_terminal(None, true, 80, 24, true), async {
        chat.close_terminal(false);
    });
    assert!(
        matches!(opened, TerminalOutcome::Opened { .. }),
        "{opened:?}"
    );
    assert!(chat.terminal().is_none());
    drawn_until(&mut host, &chat, &mut drawn, "the idle shell", |drawn| {
        drawn
            .terminals
            .as_ref()
            .is_some_and(|list| list.terminals.len() == 1 && list.terminals[0].views == 0)
    })
    .await;
    let id = drawn.terminals.as_ref().unwrap().terminals[0].id.clone();
    assert_eq!(opened, TerminalOutcome::Opened { id: id.clone() });
    assert_eq!(chat.end_terminal(&id).await, TerminalOutcome::Done);
    net.shutdown().await.unwrap();
}

/// What is typed at a terminal left open on a host that is away is dropped
/// once the host has had its moment to answer, and the chat says so: it
/// never runs when the host is back, whenever that is. Typed again then, it
/// runs, and the chat stops saying so.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_typed_at_a_terminal_out_of_reach_never_runs_later() {
    use app_runtime::values::{
        TerminalKeyPress, TerminalOutcome, TerminalRowKey, TerminalRunState,
    };
    let topology = Topology::new()
        .host("desk")
        .host_decl(net_harness::HostDecl {
            name: "studio".to_owned(),
            experiments: vec!["terminals".to_owned()],
            ..net_harness::HostDecl::default()
        })
        .link("desk", "studio")
        .agent(
            AgentDecl::new("worker", "studio")
                .kind(FakeKind::Claude)
                .steps(vec![text("hello"), Step::TurnEnd])
                .prompt("go"),
        );
    let mut net = Net::start(topology).await.unwrap();
    let (runtime, mut host) = open(&net).await;
    let chat = opened(&runtime, &worker(&net)).await;
    let mut drawn = Drawn::default();
    let typed = |text: &str| TerminalKeyPress::Text {
        text: text.to_owned(),
    };
    let at_prompt = |drawn: &Drawn| {
        drawn
            .header
            .as_ref()
            .is_some_and(|header| header.connected && header.item.state == TerminalRunState::Prompt)
    };
    let opened = chat.open_terminal(None, true, 80, 24, true).await;
    let TerminalOutcome::Opened { id } = opened else {
        panic!("not opened: {opened:?}");
    };
    drawn_until(&mut host, &chat, &mut drawn, "the prompt", at_prompt).await;

    // The tab left for another, and come back to with the host away.
    chat.close_terminal(false);
    net.sever_link("desk", "studio").unwrap();
    net.wait_link("desk", "studio", false).await.unwrap();
    chat.expect_terminal();
    chat.press_terminal(typed("echo e"));
    let opened = chat
        .open_terminal(Some(id.clone()), false, 80, 24, true)
        .await;
    assert_eq!(opened, TerminalOutcome::Opened { id });
    chat.paste_terminal("ar".to_owned());
    chat.press_terminal(typed("ly"));
    chat.terminal_row_key(TerminalRowKey::Space);
    chat.press_terminal(typed("\r"));
    drawn_until(&mut host, &chat, &mut drawn, "the keys dropped", |drawn| {
        drawn.unsent
    })
    .await;
    chat.press_terminal(typed("echo still-away\r"));

    net.restore_link("desk", "studio").await.unwrap();
    drawn.header = None;
    drawn_until(&mut host, &chat, &mut drawn, "the host back", at_prompt).await;
    assert!(drawn.unsent, "it still says so once the host is back");
    chat.press_terminal(typed("echo now\r"));
    drawn_until(&mut host, &chat, &mut drawn, "the new command", |drawn| {
        drawn.text().iter().any(|line| line == "now")
    })
    .await;
    assert!(!drawn.unsent, "what was typed last was sent");
    let screen = drawn.text().join("\n");
    assert!(
        !screen.contains("early") && !screen.contains("still-away"),
        "{screen}"
    );
    net.shutdown().await.unwrap();
}
