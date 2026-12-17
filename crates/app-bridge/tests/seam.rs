//! Real-node seam checks: each of the six design-§10 scenarios runs the same
//! sequence of user actions through `app-world` (`TestApp<DeskCore>`) and
//! through real `net-harness` daemons via `attach_desk` (`DeskApp`), then
//! asserts both produce the exact same observable outcome.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;

use app_bridge::{DeskApp, FileRead, attach_desk};
use app_core::accounts::{AccountNews, AccountsAct, SignInWent, SignedIn, Standing};
use app_core::composer::{ComposerAct, Notice};
use app_core::kit::{ChatId, Effect, FileBytes, Handed as _, HostNews, Input, Words};
use app_core::message::{MessageAct, NotAttached, NotAttachedWhy, Picked};
use app_core::new_agent::{NewAgentAct, WhyNot};
use app_core::review::ReviewAct;
use app_core::terminals::{TerminalKeyPress, TerminalRunState, TerminalState, TerminalsAct};
use app_core::{
    Act, ChatPane, DeviceLine, DevicePlace, FieldId, Offer, Page, ReviewBanner, ReviewCommentAt,
    ReviewCommentState, ReviewRowOf, ScreenMoved, Why,
};
use app_desk::{DeskChanges, DeskConfig, DeskCore, DeskIntent, DeskScreen};
use app_driver::Woken;
use app_world::{Machine, World, experiments};
use net_harness::{AgentDecl, FakeKind, HostDecl, Net, PATIENCE, Relay, Topology};
use provider_fakes::script::Step;
use ui_format::LineKind;
use ui_state::AgentKey;
use wire::ByteKey;

const ADA: &str = "ada@example.com";

// --- wake-driven real-node window harness -----------------------------------

struct Window {
    app: Arc<DeskApp>,
    copy: Option<DeskScreen>,
    effects: Vec<Effect>,
    kept: HashMap<String, Option<Vec<u8>>>,
    /// Signals that the core thread pumped new changes to take.
    moved: Receiver<()>,
    core: Option<JoinHandle<()>>,
}

impl Window {
    fn open(app: DeskApp) -> Self {
        let app = Arc::new(app);
        let (say, moved) = channel();
        let stepped = app.clone();
        let core = std::thread::spawn(move || {
            while stepped.wait_wake(-1) != Woken::Stopped {
                if stepped.pump() && say.send(()).is_err() {
                    return;
                }
            }
        });
        let mut window = Self {
            app,
            copy: None,
            effects: Vec::new(),
            kept: HashMap::new(),
            moved,
            core: Some(core),
        };
        window.apply(window.app.take());
        window
    }

    fn apply(&mut self, changes: DeskChanges) {
        let whole = changes.opened.into_iter();
        let whole = whole.map(|opened| ScreenMoved::Whole(opened.frame, opened.pages));
        let frame = changes.frame.into_iter().map(ScreenMoved::Frame);
        let shared = changes.shared.into_iter().map(ScreenMoved::Shared);
        self.copy = DeskScreen::apply(self.copy.take(), whole.chain(frame).chain(shared).collect());
        for effect in changes.effects {
            match effect {
                Effect::Keep { name, bytes } => {
                    self.kept.insert(name, bytes);
                }
                Effect::ReadKept { name } => {
                    let bytes = self.kept.get(&name).cloned().flatten();
                    self.app.kept(name, bytes);
                }
                effect => self.effects.push(effect),
            }
        }
    }

    fn send(&mut self, intent: impl Into<DeskIntent>) {
        self.apply(self.app.send(intent.into()));
    }

    fn press(&mut self, offer: &Offer) {
        let act = offer
            .ready()
            .unwrap_or_else(|| panic!("expected ready offer, got {offer:?}"))
            .clone();
        self.send(act);
    }

    fn screen(&self) -> &DeskScreen {
        self.copy.as_ref().expect("screen has been taken")
    }

    fn pane(&self) -> Option<&ChatPane> {
        let screen = self.copy.as_ref()?;
        screen.chats.get(screen.frame.chat.as_ref()?)
    }

    fn until_screen(&mut self, what: &str, shows: impl Fn(&DeskScreen) -> bool) {
        while !self.copy.as_ref().is_some_and(&shows) {
            let said = self.moved.recv_timeout(PATIENCE);
            assert!(
                said.is_ok(),
                "timed out waiting for {what}: {:?}",
                self.copy
            );
            self.apply(self.app.take());
        }
    }

    fn until_pane(&mut self, what: &str, shows: impl Fn(&ChatPane) -> bool) {
        while !self.pane().is_some_and(&shows) {
            let said = self.moved.recv_timeout(PATIENCE);
            assert!(
                said.is_ok(),
                "timed out waiting for {what}: {:?}",
                self.copy
            );
            self.apply(self.app.take());
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.app.stop();
        if let Some(core) = self.core.take() {
            let _ = core.join();
        }
    }
}

/// Ensures no real terminal processes outlive a test, even on panic.
struct TerminalReaper(PathBuf);

impl Drop for TerminalReaper {
    fn drop(&mut self) {
        let Ok(entries) = std::fs::read_dir(self.0.join("terminals")) else {
            return;
        };
        for entry in entries.flatten() {
            let pid = std::fs::read_to_string(entry.path().join("lock"))
                .ok()
                .and_then(|text| text.trim().parse::<os::Pid>().ok());
            if let Some(pid) = pid.filter(|pid| *pid > 0)
                && let Ok(process) = os::process::ProcessRef::open(pid)
            {
                let _ = process.kill();
            }
        }
    }
}

// --- shared helpers ---------------------------------------------------------

fn ready_steps() -> Vec<Step> {
    vec![
        Step::Text {
            chunks: vec!["ready".to_owned()],
        },
        Step::TurnEnd,
    ]
}

fn chat_id(profile: &[u8], host: &[u8], agent: &[u8]) -> ChatId {
    ChatId {
        profile: profile.to_vec(),
        agent: AgentKey {
            host: host.to_vec(),
            agent: agent.to_vec(),
        },
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn hyphenated_uuid(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(36);
    for (at, byte) in bytes.iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Computes the agent directory on disk inside `app-world` (`<root>/<host_hex>/agents/<uuid>`).
fn world_agent_dir(machine: &Machine, agent: &AgentKey) -> PathBuf {
    let root = machine
        .home()
        .parent()
        .expect("machine dir")
        .parent()
        .expect("world root")
        .to_path_buf();
    root.join(hex_bytes(&machine.host_id()))
        .join("agents")
        .join(hyphenated_uuid(&agent.agent))
}

/// Places a regular file at `path`, removing any existing directory there first,
/// so `create_dir_all(path)` fails deterministically on macOS and Linux even as root.
fn block_path_with_file(path: &Path) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    if path.is_dir() {
        std::fs::remove_dir_all(path).unwrap();
    }
    std::fs::write(path, b"blocked").unwrap();
}

fn is_connected(line: &DeviceLine) -> bool {
    matches!(
        line,
        DeviceLine::Local
            | DeviceLine::Direct
            | DeviceLine::Ssh
            | DeviceLine::Relayed
            | DeviceLine::Online
    )
}

// ============================================================================
// 1. A folder removed before a start
// ============================================================================

#[derive(Debug, PartialEq, Eq)]
struct StartRefusedOutcome {
    agents_created: usize,
    chat_open: bool,
    refused: bool,
    returned_words: String,
    folder_name: Option<String>,
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn folder_removed_before_start() {
    let world = {
        let mut w = World::new(1);
        let studio = w.machine("studio");
        let folder = studio.home().join("vanish");
        std::fs::create_dir_all(&folder).unwrap();
        let mut app = w.attach::<DeskCore>(studio);
        let profile = ByteKey(studio.profile());
        app.press_stale(DeskIntent::OpenPage(Page::NewAgent));
        w.settle();

        app.press_stale(Act::NewAgent(
            profile.clone(),
            NewAgentAct::InFolder {
                device: ByteKey(studio.host_id()),
                path: folder.to_string_lossy().into_owned(),
                in_repository: Some(false),
            },
        ));
        let field = FieldId::NewAgent(profile.clone());
        app.type_into(&field, "fix the login");
        w.settle();

        let start = app
            .screen()
            .pages
            .new_agent
            .as_ref()
            .expect("new agent page")
            .start
            .clone();
        assert!(
            start.ready().is_some(),
            "start should be ready before removal"
        );

        std::fs::remove_dir_all(&folder).unwrap();
        app.press(&start);
        w.settle();

        let screen = app.screen();
        let page = screen
            .pages
            .new_agent
            .as_ref()
            .expect("returned to new agent page");
        assert!(screen.agents.is_empty());
        StartRefusedOutcome {
            agents_created: studio.agents().len(),
            chat_open: screen.frame.chat.is_some(),
            refused: matches!(page.why, Some(WhyNot::Refused(_))),
            returned_words: app.written(&field).text,
            folder_name: page.folder.as_ref().map(|f| f.name.clone()),
        }
    };

    let real = {
        let tokio = tokio::runtime::Runtime::new().unwrap();
        let net = tokio
            .block_on(Net::start(Topology::new().host("desk")))
            .unwrap();
        tokio.block_on(net.set_up("desk", None)).unwrap();
        let desk = net.host("desk").unwrap();
        let folder = desk.work.join("vanish");
        std::fs::create_dir_all(&folder).unwrap();

        let mut window =
            Window::open(attach_desk(&desk.front_door, DeskConfig::default()).unwrap());
        let profile = ByteKey(desk.profile.as_bytes().to_vec());
        window.send(DeskIntent::OpenPage(Page::NewAgent));
        window.until_screen("new agent page loads device and agents", |screen| {
            screen
                .pages
                .new_agent
                .as_ref()
                .is_some_and(|page| !page.devices.is_empty() && !page.agents.is_empty())
        });

        window.send(Act::NewAgent(
            profile.clone(),
            NewAgentAct::InFolder {
                device: ByteKey(desk.host_id.as_bytes().to_vec()),
                path: folder.to_string_lossy().into_owned(),
                in_repository: Some(false),
            },
        ));
        let rev = window
            .screen()
            .pages
            .new_agent
            .as_ref()
            .expect("new agent page")
            .field
            .rev;
        window.send(Act::NewAgent(
            profile,
            NewAgentAct::Write(MessageAct::Typed {
                words: Words::plain("fix the login"),
                rev,
            }),
        ));
        window.until_screen("start offer ready", |screen| {
            screen.pages.new_agent.as_ref().is_some_and(|page| {
                page.start.ready().is_some()
                    && page.folder.as_ref().is_some_and(|f| f.name == "vanish")
            })
        });

        let start = window
            .screen()
            .pages
            .new_agent
            .as_ref()
            .expect("new agent page")
            .start
            .clone();
        std::fs::remove_dir_all(&folder).unwrap();
        window.press(&start);

        window.until_screen("refused start returned to new agent page", |screen| {
            screen.frame.chat.is_none()
                && screen
                    .pages
                    .new_agent
                    .as_ref()
                    .is_some_and(|page| page.why.is_some())
        });

        let screen = window.screen();
        let page = screen
            .pages
            .new_agent
            .as_ref()
            .expect("returned to new agent page");
        let outcome = StartRefusedOutcome {
            agents_created: screen.agents.len(),
            chat_open: screen.frame.chat.is_some(),
            refused: matches!(page.why, Some(WhyNot::Refused(_))),
            returned_words: page.field.words.text.clone(),
            folder_name: page.folder.as_ref().map(|f| f.name.clone()),
        };
        drop(window);
        tokio.block_on(net.shutdown()).unwrap();
        outcome
    };

    assert_eq!(world, real);
    assert_eq!(
        world,
        StartRefusedOutcome {
            agents_created: 0,
            chat_open: false,
            refused: true,
            returned_words: "fix the login".to_owned(),
            folder_name: Some("vanish".to_owned()),
        }
    );
}

// ============================================================================
// 2. A line added above a reviewed line
// ============================================================================

#[derive(Debug, PartialEq, Eq)]
struct ReviewMoveOutcome {
    snapshot_changed: bool,
    comment_before: ReviewCommentAt,
    comment_after: ReviewCommentAt,
    comment_text: String,
    comment_state: ReviewCommentState,
    moved_banner: bool,
}

fn find_added_line_key(pane: &ChatPane, text: &str) -> Option<String> {
    pane.review.iter().find_map(|row| match &row.of {
        ReviewRowOf::Line(line) if line.kind == LineKind::Added && line.text == text => {
            Some(row.key.clone())
        }
        _ => None,
    })
}

fn find_comment(pane: &ChatPane, text: &str) -> Option<(ReviewCommentAt, ReviewCommentState)> {
    pane.review.iter().find_map(|row| match &row.of {
        ReviewRowOf::Comment(comment) if comment.text == text => Some((comment.at, comment.state)),
        _ => None,
    })
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn line_added_above_reviewed_line() {
    let world = {
        let mut w = World::new(1);
        let studio = w.machine("studio");
        studio.write("code/b.txt", "one\ntwo\n");
        studio.repo("code");
        studio.write("code/b.txt", "one\nTWO\n");
        let agent = studio.agent_in("worker", "~/code");
        let chat = studio.chat(&agent);

        let mut app = w.attach::<DeskCore>(studio);
        app.press_stale(DeskIntent::OpenChat(chat.clone()));
        w.settle();
        app.press_stale(Act::Review(chat.clone(), ReviewAct::Open(None)));
        w.settle();

        let pane = app.screen().chats.get(&chat).expect("chat open");
        let page = pane
            .parts
            .review
            .as_ref()
            .and_then(|r| r.page.as_ref())
            .expect("review page open");
        let old_snapshot = page
            .header
            .as_ref()
            .expect("review header")
            .snapshot
            .clone();
        let line_key = find_added_line_key(pane, "TWO").expect("+TWO line present");

        app.press_stale(Act::Review(chat.clone(), ReviewAct::CommentOn(line_key)));
        w.settle();
        app.type_into(&FieldId::ReviewComment(chat.clone()), "why capitals?");
        let save = app.screen().chats[&chat]
            .parts
            .review
            .as_ref()
            .and_then(|r| r.page.as_ref())
            .and_then(|p| p.writing.as_ref())
            .expect("writing comment")
            .save
            .clone();
        app.press(&save);
        w.settle();

        let (comment_before, _) =
            find_comment(&app.screen().chats[&chat], "why capitals?").expect("draft saved");

        studio.write("code/b.txt", "zero\none\nTWO\n");
        let refresh = app.screen().chats[&chat]
            .parts
            .review
            .as_ref()
            .and_then(|r| r.page.as_ref())
            .expect("review page")
            .refresh
            .clone();
        app.press(&refresh);
        w.settle();

        let pane = &app.screen().chats[&chat];
        let page = pane
            .parts
            .review
            .as_ref()
            .and_then(|r| r.page.as_ref())
            .expect("review page after refresh");
        let new_snapshot = page
            .header
            .as_ref()
            .expect("review header after refresh")
            .snapshot
            .clone();
        let (comment_after, comment_state) =
            find_comment(pane, "why capitals?").expect("draft survived refresh");
        ReviewMoveOutcome {
            snapshot_changed: new_snapshot != old_snapshot,
            comment_before,
            comment_after,
            comment_text: "why capitals?".to_owned(),
            comment_state,
            moved_banner: page
                .banners
                .contains(&ReviewBanner::MovedDrafts { count: 1 }),
        }
    };

    let real = {
        let tokio = tokio::runtime::Runtime::new().unwrap();
        let mut worker = AgentDecl::new("worker", "desk")
            .kind(FakeKind::Claude)
            .steps(ready_steps())
            .prompt("go");
        worker.repository = Some("code".to_owned());
        let topology = Topology::new()
            .host_decl(HostDecl {
                name: "desk".to_owned(),
                repositories: vec!["code".to_owned()],
                files: BTreeMap::from([("code/b.txt".to_owned(), "one\ntwo\n".to_owned())]),
                ..HostDecl::default()
            })
            .agent(worker);
        let net = tokio.block_on(Net::start(topology)).unwrap();
        tokio.block_on(net.set_up("desk", None)).unwrap();
        let desk = net.host("desk").unwrap();
        let worker = net.agent("worker").unwrap();
        let file = desk.dir.join("repositories").join("code").join("b.txt");
        std::fs::write(&file, "one\nTWO\n").unwrap();

        let mut window =
            Window::open(attach_desk(&desk.front_door, DeskConfig::default()).unwrap());
        let chat = chat_id(
            desk.profile.as_bytes(),
            worker.host_id.as_bytes(),
            worker.id.as_bytes(),
        );
        window.send(DeskIntent::OpenChat(chat.clone()));
        window.until_pane("chat opens", |pane| {
            pane.composer.field.is_some()
                && !pane.rows.is_empty()
                && pane.composer.send == Offer::Disabled(Why::NothingWritten)
        });

        window.send(Act::Review(chat.clone(), ReviewAct::Open(None)));
        window.until_pane("review loads +TWO line", |pane| {
            pane.parts
                .review
                .as_ref()
                .and_then(|r| r.page.as_ref())
                .is_some_and(|p| p.header.is_some() && !p.opening)
                && find_added_line_key(pane, "TWO").is_some()
        });

        let pane = window.pane().expect("chat pane");
        let old_snapshot = pane
            .parts
            .review
            .as_ref()
            .and_then(|r| r.page.as_ref())
            .and_then(|p| p.header.as_ref())
            .expect("review header")
            .snapshot
            .clone();
        let line_key = find_added_line_key(pane, "TWO").expect("+TWO line");

        window.send(Act::Review(chat.clone(), ReviewAct::CommentOn(line_key)));
        window.until_pane("comment field opens", |pane| {
            pane.parts
                .review
                .as_ref()
                .and_then(|r| r.page.as_ref())
                .and_then(|p| p.writing.as_ref())
                .is_some()
        });
        let rev = window
            .pane()
            .and_then(|p| p.parts.review.as_ref())
            .and_then(|r| r.page.as_ref())
            .and_then(|p| p.writing.as_ref())
            .expect("writing comment")
            .field
            .rev;
        window.send(Act::Review(
            chat.clone(),
            ReviewAct::Typed {
                words: Words::plain("why capitals?"),
                rev,
            },
        ));
        let save = window
            .pane()
            .and_then(|p| p.parts.review.as_ref())
            .and_then(|r| r.page.as_ref())
            .and_then(|p| p.writing.as_ref())
            .expect("writing comment")
            .save
            .clone();
        window.press(&save);
        window.until_pane("draft comment saved", |pane| {
            find_comment(pane, "why capitals?").is_some()
        });
        let (comment_before, _) =
            find_comment(window.pane().expect("pane"), "why capitals?").expect("draft saved");

        std::fs::write(&file, "zero\none\nTWO\n").unwrap();
        let refresh = window
            .pane()
            .and_then(|p| p.parts.review.as_ref())
            .and_then(|r| r.page.as_ref())
            .expect("review page")
            .refresh
            .clone();
        window.press(&refresh);
        window.until_pane("review refreshed with moved draft", |pane| {
            let page = pane.parts.review.as_ref().and_then(|r| r.page.as_ref());
            let moved = page.is_some_and(|p| {
                p.header
                    .as_ref()
                    .is_some_and(|h| h.snapshot != old_snapshot)
                    && p.refresh.ready().is_some()
            });
            moved && find_comment(pane, "why capitals?").is_some()
        });

        let pane = window.pane().expect("pane");
        let page = pane
            .parts
            .review
            .as_ref()
            .and_then(|r| r.page.as_ref())
            .expect("review page");
        let new_snapshot = page.header.as_ref().expect("header").snapshot.clone();
        let (comment_after, comment_state) =
            find_comment(pane, "why capitals?").expect("draft survived refresh");
        let outcome = ReviewMoveOutcome {
            snapshot_changed: new_snapshot != old_snapshot,
            comment_before,
            comment_after,
            comment_text: "why capitals?".to_owned(),
            comment_state,
            moved_banner: page
                .banners
                .contains(&ReviewBanner::MovedDrafts { count: 1 }),
        };
        drop(window);
        tokio.block_on(net.shutdown()).unwrap();
        outcome
    };

    assert_eq!(world, real);
    assert_eq!(
        world,
        ReviewMoveOutcome {
            snapshot_changed: true,
            comment_before: ReviewCommentAt::Lines { start: 2, end: 2 },
            comment_after: ReviewCommentAt::Lines { start: 3, end: 3 },
            comment_text: "why capitals?".to_owned(),
            comment_state: ReviewCommentState::Draft,
            moved_banner: true,
        }
    );
}

// ============================================================================
// 3. The last view closed at a prompt and during a job
// ============================================================================

#[derive(Debug, PartialEq, Eq)]
struct TerminalCloseOutcome {
    shells_after_prompt_close: usize,
    shells_after_job_close: usize,
    kept_state: TerminalRunState,
    kept_views: u32,
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn last_view_closed_at_prompt_and_during_job() {
    let world = {
        let mut w = World::new(1);
        let studio = w.machine_running("studio", &[&experiments::TERMINALS]);
        let agent = studio.agent("worker");
        let chat = studio.chat(&agent);

        let mut app = w.attach::<DeskCore>(studio);
        app.press_stale(DeskIntent::OpenChat(chat.clone()));
        w.settle();

        // Part A: close the last view while at an idle prompt -> ended.
        let open = app.screen().chats[&chat]
            .terminals
            .as_ref()
            .expect("terminals")
            .open
            .clone();
        app.press(&open);
        let view = app.screen().chats[&chat]
            .terminals
            .as_ref()
            .and_then(|t| t.screen.as_ref())
            .expect("terminal screen")
            .view;
        app.press_stale(Act::Terminals(
            chat.clone(),
            TerminalsAct::Sized {
                view,
                cols: 80,
                rows: 24,
            },
        ));
        w.settle();
        w.advance(1_000);
        let terminals = app.screen().chats[&chat]
            .terminals
            .as_ref()
            .expect("terminals");
        let screen = terminals.screen.as_ref().expect("terminal screen");
        assert_eq!(screen.state, TerminalState::Live);
        assert_eq!(screen.views, 1);
        assert_eq!(terminals.shells.len(), 1);
        assert_eq!(terminals.shells[0].state, TerminalRunState::Prompt);
        assert_eq!(terminals.shells[0].views, 1);

        app.press_stale(Act::Terminals(chat.clone(), TerminalsAct::Close { view }));
        w.settle();
        w.advance(1_000);
        let shells_after_prompt_close = app.screen().chats[&chat]
            .terminals
            .as_ref()
            .expect("terminals")
            .shells
            .len();

        // Part B: close the last view while a job is running -> kept alive.
        let open = app.screen().chats[&chat]
            .terminals
            .as_ref()
            .expect("terminals")
            .open
            .clone();
        app.press(&open);
        let view = app.screen().chats[&chat]
            .terminals
            .as_ref()
            .and_then(|t| t.screen.as_ref())
            .expect("terminal screen")
            .view;
        app.press_stale(Act::Terminals(
            chat.clone(),
            TerminalsAct::Sized {
                view,
                cols: 80,
                rows: 24,
            },
        ));
        w.settle();
        w.advance(1_000);
        let [shell] = studio.terminals()[..] else {
            panic!("expected one shell: {:?}", studio.terminals());
        };
        shell.runs("cat");
        w.settle();
        w.advance(1_000);
        assert_eq!(
            app.screen().chats[&chat]
                .terminals
                .as_ref()
                .expect("terminals")
                .shells[0]
                .state,
            TerminalRunState::Running
        );

        app.press_stale(Act::Terminals(chat.clone(), TerminalsAct::Close { view }));
        w.settle();
        w.advance(1_000);
        let shells = &app.screen().chats[&chat]
            .terminals
            .as_ref()
            .expect("terminals")
            .shells;
        assert_eq!(shells.len(), 1);
        TerminalCloseOutcome {
            shells_after_prompt_close,
            shells_after_job_close: shells.len(),
            kept_state: shells[0].state,
            kept_views: shells[0].views,
        }
    };

    let real = {
        let tokio = tokio::runtime::Runtime::new().unwrap();
        let topology = Topology::new()
            .host_decl(HostDecl {
                name: "desk".to_owned(),
                experiments: vec!["terminals".to_owned()],
                ..HostDecl::default()
            })
            .agent(
                AgentDecl::new("worker", "desk")
                    .kind(FakeKind::Claude)
                    .steps(ready_steps())
                    .prompt("go"),
            );
        let net = tokio.block_on(Net::start(topology)).unwrap();
        tokio.block_on(net.set_up("desk", None)).unwrap();
        let desk = net.host("desk").unwrap();
        let worker = net.agent("worker").unwrap();
        let _reaper = TerminalReaper(node::profile_dir(&desk.data_dir, desk.profile));

        let mut window =
            Window::open(attach_desk(&desk.front_door, DeskConfig::default()).unwrap());
        let chat = chat_id(
            desk.profile.as_bytes(),
            worker.host_id.as_bytes(),
            worker.id.as_bytes(),
        );
        window.send(DeskIntent::OpenChat(chat.clone()));
        window.until_pane("terminals offered", |pane| {
            pane.terminals
                .as_ref()
                .is_some_and(|t| t.open.ready().is_some())
        });

        // Part A: open terminal, wait for prompt (OSC 133), close -> ended.
        let open = window
            .pane()
            .and_then(|p| p.terminals.as_ref())
            .expect("terminals")
            .open
            .clone();
        window.press(&open);
        window.until_pane("terminal view opened", |pane| {
            pane.terminals
                .as_ref()
                .and_then(|t| t.screen.as_ref())
                .is_some()
        });
        let view = window
            .pane()
            .and_then(|p| p.terminals.as_ref())
            .and_then(|t| t.screen.as_ref())
            .expect("terminal screen")
            .view;
        window.send(Act::Terminals(
            chat.clone(),
            TerminalsAct::Sized {
                view,
                cols: 80,
                rows: 24,
            },
        ));
        window.until_pane("terminal live at prompt", |pane| {
            pane.terminals.as_ref().is_some_and(|t| {
                t.screen
                    .as_ref()
                    .is_some_and(|s| s.state == TerminalState::Live)
                    && t.shells.len() == 1
                    && t.shells[0].state == TerminalRunState::Prompt
                    && t.shells[0].views == 1
            })
        });

        window.send(Act::Terminals(chat.clone(), TerminalsAct::Close { view }));
        window.until_pane("terminal at prompt ended after close", |pane| {
            pane.terminals
                .as_ref()
                .is_some_and(|t| t.tabs.is_empty() && t.shells.is_empty())
        });
        let shells_after_prompt_close = window
            .pane()
            .and_then(|p| p.terminals.as_ref())
            .expect("terminals")
            .shells
            .len();

        // Part B: open terminal, start blocking job, wait for Running, close -> kept alive.
        let open = window
            .pane()
            .and_then(|p| p.terminals.as_ref())
            .expect("terminals")
            .open
            .clone();
        window.press(&open);
        window.until_pane("second terminal view opened", |pane| {
            pane.terminals
                .as_ref()
                .and_then(|t| t.screen.as_ref())
                .is_some()
        });
        let view = window
            .pane()
            .and_then(|p| p.terminals.as_ref())
            .and_then(|t| t.screen.as_ref())
            .expect("terminal screen")
            .view;
        window.send(Act::Terminals(
            chat.clone(),
            TerminalsAct::Sized {
                view,
                cols: 80,
                rows: 24,
            },
        ));
        window.until_pane("second terminal live at prompt", |pane| {
            pane.terminals.as_ref().is_some_and(|t| {
                t.screen
                    .as_ref()
                    .is_some_and(|s| s.state == TerminalState::Live)
                    && t.shells.len() == 1
                    && t.shells[0].state == TerminalRunState::Prompt
                    && t.shells[0].views == 1
            })
        });

        window.send(Act::Terminals(
            chat.clone(),
            TerminalsAct::Key {
                view,
                press: TerminalKeyPress::Text {
                    text: "cat\r".to_owned(),
                },
            },
        ));
        window.until_pane("command running in terminal", |pane| {
            pane.terminals.as_ref().is_some_and(|t| {
                t.shells.len() == 1 && t.shells[0].state == TerminalRunState::Running
            })
        });

        window.send(Act::Terminals(chat.clone(), TerminalsAct::Close { view }));
        window.until_pane("running terminal detached and kept alive", |pane| {
            pane.terminals.as_ref().is_some_and(|t| {
                t.tabs.is_empty()
                    && t.shells.len() == 1
                    && t.shells[0].views == 0
                    && t.shells[0].state == TerminalRunState::Running
            })
        });

        let shells = &window
            .pane()
            .and_then(|p| p.terminals.as_ref())
            .expect("terminals")
            .shells;
        let outcome = TerminalCloseOutcome {
            shells_after_prompt_close,
            shells_after_job_close: shells.len(),
            kept_state: shells[0].state,
            kept_views: shells[0].views,
        };

        // End the kept shell cleanly before shutdown.
        let show = shells[0].show.clone();
        window.press(&show);
        window.until_pane("kept terminal reopened for cleanup", |pane| {
            pane.terminals
                .as_ref()
                .and_then(|t| t.screen.as_ref())
                .is_some()
        });
        let cleanup_view = window
            .pane()
            .and_then(|p| p.terminals.as_ref())
            .and_then(|t| t.screen.as_ref())
            .expect("terminal screen")
            .view;
        window.send(Act::Terminals(
            chat,
            TerminalsAct::EndAnyway { view: cleanup_view },
        ));
        window.until_pane("kept terminal ended on cleanup", |pane| {
            pane.terminals.as_ref().is_some_and(|t| t.shells.is_empty())
        });

        drop(window);
        tokio.block_on(net.shutdown()).unwrap();
        outcome
    };

    assert_eq!(world, real);
    assert_eq!(
        world,
        TerminalCloseOutcome {
            shells_after_prompt_close: 0,
            shells_after_job_close: 1,
            kept_state: TerminalRunState::Running,
            kept_views: 0,
        }
    );
}

// ============================================================================
// 4. Two devices paired and restarted
// ============================================================================

#[derive(Debug, PartialEq, Eq)]
struct PairedRestartOutcome {
    peer_place_before: DevicePlace,
    peer_online_before: bool,
    agent_listed_before: bool,
    peer_place_after: DevicePlace,
    peer_online_after: bool,
    agent_listed_after: bool,
    same_agent_id: bool,
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn two_devices_paired_and_restarted() {
    let world = {
        let mut w = World::new(1);
        let studio = w.machine("studio");
        let laptop = w.machine("laptop");
        w.pair(studio, laptop);
        let worker = studio.agent("worker");

        let mut app = w.attach::<DeskCore>(laptop);
        app.press_stale(DeskIntent::OpenPage(Page::Devices));
        w.settle();

        let peer_before = app
            .screen()
            .pages
            .devices
            .as_ref()
            .expect("devices page")
            .rows
            .iter()
            .find(|row| row.name == "studio")
            .expect("studio listed")
            .clone();
        app.press_stale(DeskIntent::OpenPage(Page::Fleet));
        w.settle();
        let agent_before = app
            .screen()
            .agents
            .iter()
            .find(|row| row.row.card.agent == worker)
            .map(|row| row.row.card.agent.clone());

        app.press_stale(DeskIntent::OpenPage(Page::Devices));
        w.settle();
        w.restart_daemon(studio);

        let peer_after = app
            .screen()
            .pages
            .devices
            .as_ref()
            .expect("devices page")
            .rows
            .iter()
            .find(|row| row.name == "studio")
            .expect("studio listed after restart")
            .clone();
        app.press_stale(DeskIntent::OpenPage(Page::Fleet));
        w.settle();
        let agent_after = app
            .screen()
            .agents
            .iter()
            .find(|row| row.row.card.agent == worker)
            .map(|row| row.row.card.agent.clone());

        PairedRestartOutcome {
            peer_place_before: peer_before.place,
            peer_online_before: is_connected(&peer_before.line),
            agent_listed_before: agent_before.is_some(),
            peer_place_after: peer_after.place,
            peer_online_after: is_connected(&peer_after.line),
            agent_listed_after: agent_after.is_some(),
            same_agent_id: agent_before.is_some() && agent_before == agent_after,
        }
    };

    let real = {
        let tokio = tokio::runtime::Runtime::new().unwrap();
        let topology = Topology::new()
            .host("studio")
            .host("laptop")
            .link("studio", "laptop")
            .agent(
                AgentDecl::new("worker", "studio")
                    .kind(FakeKind::Claude)
                    .steps(ready_steps())
                    .prompt("hello"),
            );
        let mut net = tokio.block_on(Net::start(topology)).unwrap();
        tokio.block_on(net.set_up("laptop", None)).unwrap();
        let laptop = net.host("laptop").unwrap().clone();
        let worker = net.agent("worker").unwrap();
        let worker_key = AgentKey {
            host: worker.host_id.as_bytes().to_vec(),
            agent: worker.id.as_bytes().to_vec(),
        };

        let mut window =
            Window::open(attach_desk(&laptop.front_door, DeskConfig::default()).unwrap());
        window.send(DeskIntent::OpenPage(Page::Devices));
        window.until_screen("paired peer online", |screen| {
            screen.pages.devices.as_ref().is_some_and(|devices| {
                devices.rows.iter().any(|row| {
                    row.name == "studio"
                        && row.place == DevicePlace::Paired
                        && is_connected(&row.line)
                })
            })
        });
        let peer_before = window
            .screen()
            .pages
            .devices
            .as_ref()
            .expect("devices page")
            .rows
            .iter()
            .find(|row| row.name == "studio")
            .expect("studio listed")
            .clone();

        window.send(DeskIntent::OpenPage(Page::Fleet));
        window.until_screen("peer's agent listed", |screen| {
            screen
                .agents
                .iter()
                .any(|row| row.row.card.agent == worker_key)
        });
        let agent_before = window
            .screen()
            .agents
            .iter()
            .find(|row| row.row.card.agent == worker_key)
            .map(|row| row.row.card.agent.clone());

        window.send(DeskIntent::OpenPage(Page::Devices));
        tokio.block_on(net.stop_daemon("studio")).unwrap();
        window.until_screen("paired peer goes offline while daemon is down", |screen| {
            screen.pages.devices.as_ref().is_some_and(|devices| {
                devices.rows.iter().any(|row| {
                    row.name == "studio"
                        && row.place == DevicePlace::Paired
                        && row.line == DeviceLine::Offline
                })
            })
        });

        tokio.block_on(net.restart_daemon("studio")).unwrap();
        window.until_screen("paired peer reconnects", |screen| {
            screen.pages.devices.as_ref().is_some_and(|devices| {
                devices.rows.iter().any(|row| {
                    row.name == "studio"
                        && row.place == DevicePlace::Paired
                        && is_connected(&row.line)
                })
            })
        });
        let peer_after = window
            .screen()
            .pages
            .devices
            .as_ref()
            .expect("devices page")
            .rows
            .iter()
            .find(|row| row.name == "studio")
            .expect("studio listed after restart")
            .clone();

        window.send(DeskIntent::OpenPage(Page::Fleet));
        window.until_screen("peer's agent reappears", |screen| {
            screen
                .agents
                .iter()
                .any(|row| row.row.card.agent == worker_key)
        });
        let agent_after = window
            .screen()
            .agents
            .iter()
            .find(|row| row.row.card.agent == worker_key)
            .map(|row| row.row.card.agent.clone());

        let outcome = PairedRestartOutcome {
            peer_place_before: peer_before.place,
            peer_online_before: is_connected(&peer_before.line),
            agent_listed_before: agent_before.is_some(),
            peer_place_after: peer_after.place,
            peer_online_after: is_connected(&peer_after.line),
            agent_listed_after: agent_after.is_some(),
            same_agent_id: agent_before.is_some() && agent_before == agent_after,
        };
        drop(window);
        tokio.block_on(net.shutdown()).unwrap();
        outcome
    };

    assert_eq!(world, real);
    assert_eq!(
        world,
        PairedRestartOutcome {
            peer_place_before: DevicePlace::Paired,
            peer_online_before: true,
            agent_listed_before: true,
            peer_place_after: DevicePlace::Paired,
            peer_online_after: true,
            agent_listed_after: true,
            same_agent_id: true,
        }
    );
}

// ============================================================================
// 5. A blob write failing
// ============================================================================

#[derive(Debug, PartialEq, Eq)]
struct BlobWriteFailOutcome {
    attaching_before_fail: bool,
    chips_after: usize,
    send_disabled: bool,
    not_attached_name: Option<String>,
    not_attached_failed: bool,
    blob_dir_still_blocked: bool,
    blob_written: bool,
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn blob_write_failing() {
    let bytes = b"hello from a failing blob write".to_vec();
    let hash = FileBytes::of(bytes.clone()).hash;
    let hash_hex = hex_bytes(&hash);

    let world = {
        let mut w = World::new(1);
        let studio = w.machine("studio");
        let agent = studio.agent("worker");
        let blobs_path = world_agent_dir(&studio, &agent).join("blobs");
        block_path_with_file(&blobs_path);

        let chat = studio.chat(&agent);
        let mut app = w.attach::<DeskCore>(studio);
        app.press_stale(DeskIntent::OpenChat(chat.clone()));
        w.settle();

        app.press_stale(Act::Composer(
            chat.clone(),
            ComposerAct::Write(MessageAct::Attach {
                files: vec![Picked {
                    source: 9,
                    name: "notes.txt".to_owned(),
                    mime: "text/plain".to_owned(),
                    size: bytes.len() as u64,
                }],
                at: None,
            }),
        ));
        w.settle();
        let composer = &app.screen().chats[&chat].composer;
        let attaching_before_fail = composer.chips.len() == 1
            && composer.chips[0].attaching
            && composer.send == Offer::Disabled(Why::StillAttaching);

        app.step(Input::FileRead {
            source: 9,
            read: Ok(FileBytes::of(bytes.clone())),
        });
        w.settle();

        let composer = &app.screen().chats[&chat].composer;
        let (not_attached_name, not_attached_failed) = match &composer.notice {
            Some(Notice::NotAttached(NotAttached { name, why })) => {
                (Some(name.clone()), matches!(why, NotAttachedWhy::Failed(_)))
            }
            _ => (None, false),
        };
        BlobWriteFailOutcome {
            attaching_before_fail,
            chips_after: composer.chips.len(),
            send_disabled: composer.send.ready().is_none(),
            not_attached_name,
            not_attached_failed,
            blob_dir_still_blocked: blobs_path.is_file(),
            blob_written: blobs_path.join(&hash_hex).exists(),
        }
    };

    let real = {
        let tokio = tokio::runtime::Runtime::new().unwrap();
        let topology = Topology::new().host("desk").agent(
            AgentDecl::new("worker", "desk")
                .kind(FakeKind::Claude)
                .steps(ready_steps())
                .prompt("go"),
        );
        let net = tokio.block_on(Net::start(topology)).unwrap();
        tokio.block_on(net.set_up("desk", None)).unwrap();
        let desk = net.host("desk").unwrap();
        let worker = net.agent("worker").unwrap();
        let blobs_path = net.agent_dir("worker").unwrap().join("blobs");
        block_path_with_file(&blobs_path);

        let mut window =
            Window::open(attach_desk(&desk.front_door, DeskConfig::default()).unwrap());
        let chat = chat_id(
            desk.profile.as_bytes(),
            worker.host_id.as_bytes(),
            worker.id.as_bytes(),
        );
        window.send(DeskIntent::OpenChat(chat.clone()));
        window.until_pane("chat opens", |pane| {
            pane.composer.field.is_some()
                && !pane.rows.is_empty()
                && pane.composer.send == Offer::Disabled(Why::NothingWritten)
        });

        window.send(Act::Composer(
            chat,
            ComposerAct::Write(MessageAct::Attach {
                files: vec![Picked {
                    source: 9,
                    name: "notes.txt".to_owned(),
                    mime: "text/plain".to_owned(),
                    size: bytes.len() as u64,
                }],
                at: None,
            }),
        ));
        let composer = &window.pane().expect("pane").composer;
        let attaching_before_fail = composer.chips.len() == 1
            && composer.chips[0].attaching
            && composer.send == Offer::Disabled(Why::StillAttaching);

        let (app, read) = (window.app.clone(), bytes.clone());
        std::thread::spawn(move || app.file_read(9, FileRead::Read(read)));
        window.until_pane("blob write failure surfaced", |pane| {
            pane.composer.notice.is_some() && pane.composer.chips.is_empty()
        });

        assert_eq!(window.app.blob(hash.into()), None);
        let composer = &window.pane().expect("pane").composer;
        let (not_attached_name, not_attached_failed) = match &composer.notice {
            Some(Notice::NotAttached(NotAttached { name, why })) => {
                (Some(name.clone()), matches!(why, NotAttachedWhy::Failed(_)))
            }
            _ => (None, false),
        };
        let outcome = BlobWriteFailOutcome {
            attaching_before_fail,
            chips_after: composer.chips.len(),
            send_disabled: composer.send.ready().is_none(),
            not_attached_name,
            not_attached_failed,
            blob_dir_still_blocked: blobs_path.is_file(),
            blob_written: blobs_path.join(&hash_hex).exists(),
        };
        drop(window);
        tokio.block_on(net.shutdown()).unwrap();
        outcome
    };

    assert_eq!(world, real);
    assert_eq!(
        world,
        BlobWriteFailOutcome {
            attaching_before_fail: true,
            chips_after: 0,
            send_disabled: true,
            not_attached_name: Some("notes.txt".to_owned()),
            not_attached_failed: true,
            blob_dir_still_blocked: true,
            blob_written: false,
        }
    );
}

// ============================================================================
// 6. Sign out and return
// ============================================================================

#[derive(Debug, PartialEq, Eq)]
struct SignOutReturnOutcome {
    standing_initial: Standing,
    standing_signed_out: Standing,
    standing_returned: Standing,
    email_initial: String,
    email_signed_out: String,
    email_returned: String,
    same_profile: bool,
    agents_initial: usize,
    agents_signed_out: usize,
    agents_returned: usize,
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn sign_out_and_return() {
    let world = {
        let mut w = World::new(1);
        let studio = w.machine("studio");
        studio.agent("worker");
        w.at_account(ADA, |account| account.pays = true);
        studio.sign_in(ADA);

        let mut app = w.attach::<DeskCore>(studio);
        app.press_stale(DeskIntent::OpenPage(Page::Accounts));
        w.settle();

        let initial = app
            .screen()
            .pages
            .account
            .as_ref()
            .expect("account view")
            .account
            .clone();
        let agents_initial = app.screen().agents.len();

        app.press_stale(Act::Accounts(AccountsAct::SignOut(initial.profile.clone())));
        w.settle();

        let signed_out = app
            .screen()
            .pages
            .account
            .as_ref()
            .expect("account view after sign out")
            .account
            .clone();
        let agents_signed_out = app.screen().agents.len();

        let returned_account = w.sign_in_a_browser(ADA);
        app.host(HostNews::Account(AccountNews::SignIn(
            SignInWent::SignedIn(returned_account),
        )));
        w.settle();

        let returned = app
            .screen()
            .pages
            .account
            .as_ref()
            .expect("account view after return")
            .account
            .clone();
        let agents_returned = app.screen().agents.len();

        SignOutReturnOutcome {
            standing_initial: initial.standing,
            standing_signed_out: signed_out.standing,
            standing_returned: returned.standing,
            email_initial: initial.email,
            email_signed_out: signed_out.email,
            email_returned: returned.email,
            same_profile: initial.profile == signed_out.profile
                && signed_out.profile == returned.profile,
            agents_initial,
            agents_signed_out,
            agents_returned,
        }
    };

    let real = {
        let tokio = tokio::runtime::Runtime::new().unwrap();
        let topology = Topology::new()
            .relay(&["ada"])
            .host_decl(HostDecl {
                name: "desk".to_owned(),
                account: Some("ada".to_owned()),
                ..HostDecl::default()
            })
            .agent(
                AgentDecl::new("worker", "desk")
                    .kind(FakeKind::Claude)
                    .steps(ready_steps())
                    .prompt("go"),
            );
        let net = tokio.block_on(Net::start(topology)).unwrap();
        tokio.block_on(net.set_up("desk", None)).unwrap();
        let desk = net.host("desk").unwrap();

        let mut window =
            Window::open(attach_desk(&desk.front_door, DeskConfig::default()).unwrap());
        window.send(DeskIntent::OpenPage(Page::Accounts));
        window.until_screen("profile signed in with agent listed", |screen| {
            screen
                .pages
                .account
                .as_ref()
                .is_some_and(|view| view.account.standing == Standing::Pro)
                && screen.agents.len() == 1
        });

        let initial = window
            .screen()
            .pages
            .account
            .as_ref()
            .expect("account view")
            .account
            .clone();
        let agents_initial = window.screen().agents.len();

        window.send(Act::Accounts(AccountsAct::SignOut(initial.profile.clone())));
        window.until_screen("profile signed out", |screen| {
            screen.pages.account.as_ref().is_some_and(|view| {
                view.account.standing == Standing::SignedOut
                    && view.account.sign_in.ready().is_some()
            })
        });

        let signed_out = window
            .screen()
            .pages
            .account
            .as_ref()
            .expect("account view after sign out")
            .account
            .clone();
        let agents_signed_out = window.screen().agents.len();

        let returned_account = SignedIn {
            service: net.relay().unwrap().url().to_owned(),
            subject: "ada".to_owned(),
            email: ADA.to_owned(),
            session_token: Relay::login("ada"),
        };
        let changes = window.app.host(HostNews::Account(AccountNews::SignIn(
            SignInWent::SignedIn(returned_account),
        )));
        window.apply(changes);

        window.until_screen("profile signed back in", |screen| {
            screen.pages.account.as_ref().is_some_and(|view| {
                view.account.standing == Standing::Pro && view.signing_in.is_none()
            }) && screen.agents.len() == 1
        });

        let returned = window
            .screen()
            .pages
            .account
            .as_ref()
            .expect("account view after return")
            .account
            .clone();
        let agents_returned = window.screen().agents.len();

        let outcome = SignOutReturnOutcome {
            standing_initial: initial.standing,
            standing_signed_out: signed_out.standing,
            standing_returned: returned.standing,
            email_initial: initial.email,
            email_signed_out: signed_out.email,
            email_returned: returned.email,
            same_profile: initial.profile == signed_out.profile
                && signed_out.profile == returned.profile,
            agents_initial,
            agents_signed_out,
            agents_returned,
        };
        drop(window);
        tokio.block_on(net.shutdown()).unwrap();
        outcome
    };

    assert_eq!(world, real);
    assert_eq!(
        world,
        SignOutReturnOutcome {
            standing_initial: Standing::Pro,
            standing_signed_out: Standing::SignedOut,
            standing_returned: Standing::Pro,
            email_initial: ADA.to_owned(),
            email_signed_out: ADA.to_owned(),
            email_returned: ADA.to_owned(),
            same_profile: true,
            agents_initial: 1,
            agents_signed_out: 1,
            agents_returned: 1,
        }
    );
}
