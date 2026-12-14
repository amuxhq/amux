//! The terminal client's storybook: named whole screens, each drawn by the
//! client's own views from data, with no daemon, provider or network behind
//! it.
//!
//! A story is one whole screen a person reaches, in one state that changes
//! how the screen is put together; one piece in one variant (a row kind, an
//! ask card, a message inside an otherwise identical screen) is a component
//! example in `tui::vocabulary` instead. Which stories there are, their
//! order and what each shows is `tests/stories.json`, the list the phone's
//! storybook is held to as well: [`all`] draws exactly its terminal
//! stories, in its order, and a test fails when the two differ.
//!
//! A story is a picture, not a live client. Home is the authored fleet the
//! component goldens use, with the keys a person would press to open hosts,
//! a filter or a new agent; a chat is a session replayed from a recorded
//! interpreter fixture up to the moment it shows. The first segment of a
//! name is its group.

use std::sync::LazyLock;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use interpret::acp::Acp;
use interpret::claude::Claude;
use interpret::codex::Codex;
use interpret::{Committer, Replayed, replay};
use ratatui::Frame;
use ratatui::layout::Rect;
use serde::Deserialize;
use tui::Theme;
use tui::chat::ChatView;
use tui::pair::{Offer, PairNews};
use tui::report::Report;
use tui::sessions::{agent, caught_up, host_entry, offered, offered_providers};
use tui::setup_scenes::{SettingsScene, SetupScene};
use tui::usage_scenes::UsageScene;
use tui::vocabulary::{ChatScene, HomeScene};
use ui_state::{Connection, FleetMsg, FleetState, InputOutcome, Msg, PhaseView, SessionState};
use wire::add_over_ssh_response::News;
use wire::{AddStage, Kind};

/// The storybook the clients are held to.
const LIST: &str = include_str!("../../../tests/stories.json");

#[derive(Deserialize)]
struct List {
    stories: Vec<Listed>,
}

/// One story of the list.
#[derive(Deserialize)]
pub struct Listed {
    pub name: String,
    pub shows: String,
    pub clients: Vec<String>,
}

static LISTED: LazyLock<Vec<Listed>> = LazyLock::new(|| {
    serde_json::from_str::<List>(LIST)
        .unwrap_or_else(|error| panic!("tests/stories.json: {error}"))
        .stories
});

/// The list's terminal stories, in its order.
pub fn listed() -> impl Iterator<Item = &'static Listed> {
    LISTED
        .iter()
        .filter(|story| story.clients.iter().any(|client| client == "terminal"))
}

pub struct Story {
    pub id: &'static str,
    /// What the story shows, in a sentence, as the list says.
    pub shows: &'static str,
    /// Longer than any screen: a capture also draws it whole, as tall as
    /// it runs, so every line of it can be read.
    pub whole: bool,
    build: fn() -> Scene,
}

impl Story {
    /// The story's group: the first segment of its name.
    pub fn group(&self) -> &'static str {
        self.id.split('.').next().unwrap_or(self.id)
    }

    /// The screen, made afresh.
    pub fn scene(&self) -> Scene {
        (self.build)()
    }
}

/// One whole screen, ready to draw at any size.
pub enum Scene {
    /// An onboarding screen.
    Setup(Box<SetupScene>),
    Settings(Box<SettingsScene>),
    Usage(Box<UsageScene>),
    Home(Box<HomeScene>),
    Chat(Box<ChatScene>),
    /// Report a problem, over the screen it froze: the screen is drawn
    /// first and frozen as drawn, as the client freezes it at the key.
    Report(Box<Scene>),
}

impl Scene {
    pub fn draw(&mut self, frame: &mut Frame<'_>, area: Rect, theme: Theme) {
        match self {
            Scene::Setup(setup) => setup.draw(frame, area, theme),
            Scene::Settings(settings) => settings.draw(frame, area, theme),
            Scene::Usage(usage) => usage.draw(frame, area, theme),
            Scene::Home(home) => home.draw(frame, area, theme),
            Scene::Chat(chat) => chat.draw(frame, area, theme),
            Scene::Report(under) => {
                under.draw(frame, area, theme);
                let frozen = frame.buffer_mut().clone();
                Report::new(frozen, theme, None).draw(frame, area, theme);
            }
        }
    }
}

/// A story the list's terminal stories name, with what the list says it
/// shows; a name the list lacks is a mistake here.
fn story(id: &'static str, build: fn() -> Scene) -> Story {
    let shows = listed()
        .find(|listed| listed.name == id)
        .unwrap_or_else(|| panic!("{id} is not a terminal story in tests/stories.json"));
    Story {
        id,
        shows: &shows.shows,
        whole: false,
        build,
    }
}

/// A [`story`] longer than any screen, captured whole as well.
fn whole(id: &'static str, build: fn() -> Scene) -> Story {
    Story {
        whole: true,
        ..story(id, build)
    }
}

/// Every story, in the order the storybook steps through them: the list's.
pub fn all() -> Vec<Story> {
    use tui::setup_scenes as setup;
    vec![
        // Onboarding.
        story("onboarding.welcome", || {
            Scene::Setup(Box::new(setup::welcome()))
        }),
        story("onboarding.welcome-rename", || {
            Scene::Setup(Box::new(setup::welcome_rename()))
        }),
        story("onboarding.pair", || Scene::Setup(Box::new(setup::pair()))),
        story("onboarding.pair-cant-find", || {
            Scene::Setup(Box::new(setup::pair_cant_find()))
        }),
        story("onboarding.pair-through-account", || {
            Scene::Setup(Box::new(setup::pair_through_account()))
        }),
        story("onboarding.pair-account-first-tailscale", || {
            Scene::Setup(Box::new(setup::pair_account_first_tailscale()))
        }),
        story("onboarding.pair-free-plan", || {
            Scene::Setup(Box::new(setup::pair_free_plan()))
        }),
        story("onboarding.pair-over-ssh", || {
            Scene::Setup(Box::new(setup::pair_over_ssh()))
        }),
        story("onboarding.pairing", || {
            Scene::Setup(Box::new(setup::pairing()))
        }),
        story("onboarding.pair-asked", || {
            Scene::Setup(Box::new(setup::pair_asked()))
        }),
        story("onboarding.paired", || {
            Scene::Setup(Box::new(setup::paired()))
        }),
        story("onboarding.sign-in", || {
            Scene::Setup(Box::new(setup::sign_in()))
        }),
        story("onboarding.sign-in-waiting", || {
            Scene::Setup(Box::new(setup::sign_in_waiting()))
        }),
        story("onboarding.sign-in-unopened", || {
            Scene::Setup(Box::new(setup::sign_in_unopened()))
        }),
        story("onboarding.welcome-over-ssh", || {
            Scene::Setup(Box::new(setup::welcome_over_ssh()))
        }),
        story("onboarding.account-over-ssh", || {
            Scene::Setup(Box::new(setup::account_over_ssh()))
        }),
        story("onboarding.sign-in-over-ssh", || {
            Scene::Setup(Box::new(setup::sign_in_over_ssh()))
        }),
        story("onboarding.sign-in-offer", || {
            Scene::Setup(Box::new(setup::sign_in_offer()))
        }),
        story("onboarding.sign-in-phone", || {
            Scene::Setup(Box::new(setup::sign_in_phone()))
        }),
        story("onboarding.repositories", || {
            Scene::Setup(Box::new(setup::repositories()))
        }),
        story("onboarding.repositories-add", || {
            Scene::Setup(Box::new(setup::repositories_add()))
        }),
        story("onboarding.home-cards", || {
            let mut home = tui::vocabulary::authored_home();
            home.home.cards = vec![
                ui_view::HomeCard::TryFromPhone {
                    phone: "Ada’s iPhone".into(),
                },
                ui_view::HomeCard::Trial { days: 7 },
            ];
            Scene::Home(Box::new(home))
        }),
        // The agent list.
        story("fleet.first-run", || Scene::Home(Box::new(first_run()))),
        story("fleet.busy", || {
            Scene::Home(Box::new(tui::vocabulary::authored_home()))
        }),
        story("fleet.filter", || filtered("spec")),
        story("fleet.no-matches", || filtered("zebra")),
        story("fleet.settle", settle),
        story("fleet.delete", || {
            let mut home = tui::vocabulary::authored_home();
            home.key(KeyCode::Char('G'));
            home.key(KeyCode::Char('x'));
            Scene::Home(Box::new(home))
        }),
        story("fleet.rename", || {
            let mut home = tui::vocabulary::authored_home();
            home.key(KeyCode::Char('r'));
            for c in "-v2".chars() {
                home.key(KeyCode::Char(c));
            }
            Scene::Home(Box::new(home))
        }),
        story("fleet.finish-setup", || {
            let mut home = first_run();
            home.home.finish = 3;
            home.key(KeyCode::Down);
            Scene::Home(Box::new(home))
        }),
        // Hosts.
        story("hosts.list", hosts),
        story("hosts.empty", || {
            let mut home = first_run();
            home.key(KeyCode::Char('h'));
            Scene::Home(Box::new(home))
        }),
        // Adding a machine over SSH.
        story("add.machine", || Scene::Home(Box::new(adding_home()))),
        story("add.question", || {
            added([
                News::Doing(AddStage::Connect as i32),
                News::Question(wire::SshQuestion {
                    text: "ada@nova's password:".to_owned(),
                    secret: true,
                }),
            ])
        }),
        story("add.steps", || {
            added([ssh_found(""), News::Doing(AddStage::Pair as i32)])
        }),
        story("add.failed", || {
            added([News::Failed(wire::AddFailed {
                stage: AddStage::Install as i32,
                message: "no space left on device".to_owned(),
                ..Default::default()
            })])
        }),
        story("add.done", || {
            added([
                ssh_found("bob@example.com"),
                News::Added(wire::AddedMachine {
                    run_there: "sudo loginctl enable-linger ada".to_owned(),
                    others: vec!["iPhone".to_owned()],
                    ..Default::default()
                }),
            ])
        }),
        // Usage.
        whole("usage.overview", || {
            Scene::Usage(Box::new(tui::usage_scenes::overview()))
        }),
        whole("usage.account", || {
            Scene::Usage(Box::new(tui::usage_scenes::account()))
        }),
        story("usage.today", || {
            Scene::Usage(Box::new(tui::usage_scenes::today()))
        }),
        story("usage.no-limits", || {
            Scene::Usage(Box::new(tui::usage_scenes::no_limits()))
        }),
        story("usage.blocked", || {
            Scene::Usage(Box::new(tui::usage_scenes::blocked()))
        }),
        // Pairing.
        story("pair.compare", || {
            let mut home = asking_home();
            home.home.pair_news(PairNews::Compare {
                token: b"ask".to_vec(),
                name: "den-mini".to_owned(),
                number: Some(482_913),
                offer: Offer::pair(Some(setup::others(&["winvm"]))),
            });
            Scene::Home(Box::new(home))
        }),
        story("pair.nobody", || {
            let mut home = asking_home();
            home.home
                .pair_news(PairNews::Ended(ui_view::PairEnd::Unanswered));
            Scene::Home(Box::new(home))
        }),
        story("pair.nobody-over-ssh", || {
            let mut home = asking_home();
            home.home.ssh.machines.push(ssh_machine("den-mini", true));
            home.home
                .pair_news(PairNews::Ended(ui_view::PairEnd::Unanswered));
            Scene::Home(Box::new(home))
        }),
        story("pair.asked", || {
            let mut home = tui::vocabulary::authored_home();
            home.home.asks_changed(vec![setup::ask()]);
            Scene::Home(Box::new(home))
        }),
        story("pair.asked-open", || {
            let mut home = tui::vocabulary::authored_home();
            home.home.asks_changed(vec![setup::ask_others()]);
            home.key(KeyCode::Char('g'));
            home.key(KeyCode::Enter);
            Scene::Home(Box::new(home))
        }),
        whole("pair.add", || {
            let mut home = devices_home();
            home.key(KeyCode::Char('a'));
            home.home.pair_news(PairNews::Code(
                setup::LINK.to_owned(),
                Offer::pair(Some(setup::others(&["winvm"]))),
            ));
            Scene::Home(Box::new(home))
        }),
        // A new agent.
        story("new-agent.claude", || {
            let mut home = tui::vocabulary::authored_home();
            home.key(KeyCode::Char('n'));
            home.offer("claude", &claude_offer());
            Scene::Home(Box::new(home))
        }),
        story("new-agent.browsing", || {
            let mut home = tui::vocabulary::authored_home();
            home.key(KeyCode::Char('n'));
            home.offer("claude", &claude_offer());
            home.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
            home.key(KeyCode::Char('d'));
            home.home.take_choices(tui::vocabulary::used_folders());
            Scene::Home(Box::new(home))
        }),
        story("new-agent.path", || {
            let mut home = tui::vocabulary::authored_home();
            home.key(KeyCode::Char('n'));
            home.offer("claude", &claude_offer());
            home.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
            home.key(KeyCode::Char('d'));
            for c in "~/src/".chars() {
                home.key(KeyCode::Char(c));
            }
            home.home.take_choices(tui::vocabulary::typed_folders());
            Scene::Home(Box::new(home))
        }),
        story("new-agent.agents", || {
            let mut home = tui::vocabulary::authored_home();
            home.key(KeyCode::Char('n'));
            home.offer("claude", &claude_offer());
            home.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
            home.key(KeyCode::Char('a'));
            Scene::Home(Box::new(home))
        }),
        // Chats.
        story("chat.loading", loading),
        story("chat.working", || {
            chat(Kind::Claude, "recorded_multi_turn", Pick::Working)
        }),
        story("chat.conversation", || {
            chat(Kind::Claude, "recorded_multi_turn", Pick::Last)
        }),
        whole("chat.markdown", || {
            Scene::Chat(Box::new(tui::vocabulary::chat_markdown()))
        }),
        story("chat.formatted", || {
            Scene::Chat(Box::new(tui::vocabulary::chat_formatted()))
        }),
        story("chat.asking", || {
            chat(Kind::Claude, "recorded_question_asked", Pick::Asking)
        }),
        story("chat.subagents", || subagents(None)),
        story("chat.subagent", || subagents(Some(0))),
        story("chat.plan", || {
            chat(Kind::Claude, "recorded_plan_reviewed", Pick::LastAsking)
        }),
        story("chat.queued", || {
            chat(Kind::Claude, "recorded_steer_folded", Pick::Queued)
        }),
        story("chat.acp", || chat(Kind::Acp, "opencode-edit", Pick::Last)),
        story("chat.acp-permission", || {
            chat(Kind::Acp, "opencode-allow_always", Pick::Asking)
        }),
        story("chat.acp-form", || {
            chat(Kind::Acp, "agy-question", Pick::Asking)
        }),
        story("chat.acp-queued", acp_queued),
        story("chat.acp-ended", acp_ended),
        story("chat.away", draft_while_away),
        story("chat.exited", exited_with_a_draft),
        story("chat.signed-out", || {
            chat(Kind::Claude, "recorded_sign_in_problem", Pick::Last)
        }),
        story("chat.overview", || {
            Scene::Chat(Box::new(tui::vocabulary::chat_overview()))
        }),
        story("chat.overview-stop", || {
            Scene::Chat(Box::new(tui::vocabulary::chat_overview_stop()))
        }),
        story("chat.settings", || {
            Scene::Chat(Box::new(tui::vocabulary::chat_settings()))
        }),
        story("chat.commands", || {
            Scene::Chat(Box::new(tui::vocabulary::chat_commands("/")))
        }),
        story("chat.commands-typed", || {
            Scene::Chat(Box::new(tui::vocabulary::chat_commands("/re")))
        }),
        story("chat.permissions", || {
            Scene::Chat(Box::new(tui::vocabulary::chat_permissions()))
        }),
        // Review.
        story("review.page", || {
            Scene::Chat(Box::new(tui::vocabulary::reviewing(
                tui::vocabulary::review_first_look(),
            )))
        }),
        story("review.since-last", || {
            Scene::Chat(Box::new(tui::vocabulary::reviewing(
                tui::vocabulary::review_since_last(),
            )))
        }),
        story("review.drafts-stale", || {
            Scene::Chat(Box::new(tui::vocabulary::reviewing(
                tui::vocabulary::review_drafts_stale(),
            )))
        }),
        story("review.empty", || {
            Scene::Chat(Box::new(tui::vocabulary::reviewing(
                tui::vocabulary::review_empty(),
            )))
        }),
        story("review.round", || {
            Scene::Chat(Box::new(tui::vocabulary::reviewing_round()))
        }),
        story("review.offer", || {
            Scene::Chat(Box::new(tui::vocabulary::reviewing(
                tui::vocabulary::review_offer(),
            )))
        }),
        story("review.search", || {
            Scene::Chat(Box::new(tui::vocabulary::reviewing(
                tui::vocabulary::review_search(),
            )))
        }),
        story("review.beside", || {
            Scene::Chat(Box::new(tui::vocabulary::review_beside()))
        }),
        // Files.
        story("files.tree", || {
            Scene::Chat(Box::new(tui::vocabulary::files_tree()))
        }),
        story("files.full", || {
            Scene::Chat(Box::new(tui::vocabulary::files_full()))
        }),
        story("files.offline", || {
            Scene::Chat(Box::new(tui::vocabulary::files_offline()))
        }),
        story("files.refused", || {
            Scene::Chat(Box::new(tui::vocabulary::files_refused()))
        }),
        story("file.page", || {
            Scene::Chat(Box::new(tui::vocabulary::files_file()))
        }),
        // Settings.
        story("settings.machine", || {
            Scene::Settings(Box::new(setup::settings_page(true)))
        }),
        story("settings.machine-signed-out", || {
            Scene::Settings(Box::new(setup::settings_page(false)))
        }),
        story("settings.experiment-applying", || {
            Scene::Settings(Box::new(setup::settings_applying()))
        }),
        story("settings.nightly", || {
            Scene::Settings(Box::new(setup::settings_nightly()))
        }),
        // Reporting a problem.
        story("report.ready", || {
            Scene::Report(Box::new(Scene::Home(Box::new(
                tui::vocabulary::authored_home(),
            ))))
        }),
    ]
}

/// Home narrowed by `/` to the agents whose names match `word`.
fn filtered(word: &str) -> Scene {
    let mut home = tui::vocabulary::authored_home();
    home.key(KeyCode::Char('/'));
    for c in word.chars() {
        home.key(KeyCode::Char(c));
    }
    Scene::Home(Box::new(home))
}

/// The Stop window over the working agent, which has background jobs and
/// a subagent for the window to name.
fn settle() -> Scene {
    use wire::inventory_event::Of;

    let mut home = tui::vocabulary::authored_home();
    let key = ui_state::agent_key(home.fleet.find(b"quiet-heron").expect("listed"));
    let mut working = home.fleet.agent(&key).expect("listed").clone();
    working.status_mut().background_jobs = 2;
    working.descendants = 1;
    home.fleet
        .update(FleetMsg::Event(Box::new(wire::InventoryEvent {
            of: Some(Of::Agent(working)),
        })));
    home.home.select(key);
    home.key(KeyCode::Char('x'));
    Scene::Home(Box::new(home))
}

/// The hosts window over home, with a paired machine reached through the
/// relay and one found nearby that is not paired.
fn hosts() -> Scene {
    Scene::Home(Box::new(devices_home()))
}

/// The devices window open over home.
fn devices_home() -> tui::vocabulary::HomeScene {
    use wire::inventory_event::Of;

    let mut home = tui::vocabulary::authored_home();
    for host in [
        wire::HostEntry::trusted_host(
            b"laptop".as_slice(),
            "laptop",
            wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Relay)),
        ),
        wire::HostEntry::candidate_host(
            b"den-mini".as_slice(),
            "den-mini",
            vec!["192.168.1.24:7420".into()],
        ),
    ] {
        home.fleet
            .update(FleetMsg::Event(Box::new(wire::InventoryEvent {
                of: Some(Of::Host(host)),
            })));
    }
    home.home.ssh = tui::add_machine::SshMachines {
        machines: vec![ssh_machine("nova", true), ssh_machine("nova-test", false)],
        others: vec!["iPhone".to_owned()],
        account: Some("ada@example.com".to_owned()),
    };
    home.key(KeyCode::Char('h'));
    home
}

/// The one device ready to pair just asked, from the devices window.
fn asking_home() -> tui::vocabulary::HomeScene {
    let mut home = devices_home();
    home.key(KeyCode::Enter);
    home
}

fn ssh_machine(name: &str, on_tailnet: bool) -> wire::SshMachine {
    let platform = if on_tailnet {
        wire::Platform::Linux
    } else {
        wire::Platform::Unspecified
    };
    wire::SshMachine {
        target: name.to_owned(),
        name: name.to_owned(),
        user: "ada".to_owned(),
        platform: platform as i32,
        on_tailnet,
        in_config: !on_tailnet,
    }
}

fn ssh_found(account: &str) -> News {
    News::Found(wire::SshFound {
        version: "0.11.0".to_owned(),
        installed: account.is_empty(),
        account: account.to_owned(),
    })
}

/// The window that adds nova over SSH.
fn adding_home() -> tui::vocabulary::HomeScene {
    let mut home = devices_home();
    home.key(KeyCode::Down);
    home.key(KeyCode::Enter);
    home
}

/// The same once Add was pressed and `news` came.
fn added(news: impl IntoIterator<Item = News>) -> Scene {
    let mut home = adding_home();
    home.key(KeyCode::Enter);
    for news in news {
        home.home.add_news(news);
    }
    Scene::Home(Box::new(home))
}

/// A chat just opened: nothing of it held yet, and long enough since it
/// opened that it says it is loading.
fn loading() -> Scene {
    let opened = 1_790_000_000_000;
    let mut state = SessionState::new(agent(Kind::Claude), tui::chat::layout::CAP as usize);
    state.update(Msg::Connection(Connection::Live));
    Scene::Chat(Box::new(ChatScene {
        view: ChatView::new(b"agent".to_vec(), opened),
        state,
        now: opened + 1_000,
    }))
}

/// Which moment of a recorded session a story shows.
enum Pick {
    /// The first frame with a turn at work and something already said.
    Working,
    /// The first frame with an ask open.
    Asking,
    /// The last frame with an ask open, past any the turn asked first.
    LastAsking,
    /// The first frame with a prompt queued behind the turn.
    Queued,
    /// Where the recording ends.
    Last,
}

fn chat(kind: Kind, fixture: &str, pick: Pick) -> Scene {
    Scene::Chat(Box::new(recorded(kind, fixture, pick)))
}

/// A recorded session at the frame `pick` names.
fn recorded(kind: Kind, fixture: &str, pick: Pick) -> ChatScene {
    let frames = replayed(kind, fixture);
    let found = match pick {
        Pick::Working => frames
            .iter()
            .find(|(state, _)| state.phase() == PhaseView::Working && state.transcript().len() > 2),
        Pick::Asking => frames
            .iter()
            .find(|(state, _)| ui_view::ask_card(state).is_some()),
        Pick::LastAsking => frames
            .iter()
            .rfind(|(state, _)| ui_view::ask_card(state).is_some()),
        Pick::Queued => frames.iter().find(|(state, _)| !state.queue().is_empty()),
        Pick::Last => frames.last(),
    };
    let (state, now) = found
        .cloned()
        .unwrap_or_else(|| panic!("{fixture}: no frame shows what its story names"));
    ChatScene {
        view: ChatView::new(b"agent".to_vec(), now),
        state,
        now,
    }
}

/// A prompt queued behind an ACP agent's turn, highlighted so its controls
/// show: the agent takes no prompt into a running turn, so there is no
/// send-now among them.
fn acp_queued() -> Scene {
    let mut scene = recorded(Kind::Acp, "opencode-mid_turn", Pick::Queued);
    let theme = Theme::dark(tui::ColorMode::TrueColor);
    scene
        .view
        .key(&scene.state, KeyEvent::from(KeyCode::Up), theme);
    Scene::Chat(Box::new(scene))
}

/// An ACP agent that exited and cannot reopen its conversation: no field
/// to type in, only why.
fn acp_ended() -> Scene {
    // OpenCode as an agent that offered no way to reopen a session.
    let frames = replayed_as(Kind::Acp, "opencode-prompt", |snapshot| {
        if let Some(can) = &mut snapshot.capabilities {
            can.resumable = false;
        }
    });
    let (mut state, now) = frames.last().cloned().expect("the recording has frames");
    let mut exited = state.agent().clone();
    exited.lifecycle = wire::Lifecycle::Exited as i32;
    exited.exit = Some(wire::IncarnationEnd::new(
        wire::ExitCause::ProviderExited,
        None,
    ));
    state.update(Msg::Entry(exited));
    assert_eq!(state.composer(), ui_state::Composer::Ended);
    let mut scene = ChatScene {
        view: ChatView::new(b"agent".to_vec(), now),
        state,
        now,
    };
    // What is typed has nowhere to go.
    let theme = Theme::dark(tui::ColorMode::TrueColor);
    for c in "one more thing".chars() {
        scene
            .view
            .key(&scene.state, KeyEvent::from(KeyCode::Char(c)), theme);
    }
    Scene::Chat(Box::new(scene))
}

fn draft_while_away() -> Scene {
    let mut scene = recorded(Kind::Claude, "recorded_multi_turn", Pick::Last);
    scene.state.update(Msg::Host(wire::HostEntry {
        host: Some(wire::Host {
            host_id: b"host".to_vec(),
            name: "studio".into(),
            ..Default::default()
        }),
        ..Default::default()
    }));
    scene.state.update(Msg::Event(wire::SessionEvent {
        of: Some(wire::session_event::Of::Detached(wire::Detached {})),
    }));
    let theme = Theme::dark(tui::ColorMode::TrueColor);
    for c in "Now say the word back to me.".chars() {
        scene
            .view
            .key(&scene.state, KeyEvent::from(KeyCode::Char(c)), theme);
    }
    Scene::Chat(Box::new(scene))
}

fn exited_with_a_draft() -> Scene {
    let mut scene = recorded(Kind::Claude, "recorded_failing_command", Pick::Last);
    let mut exited = scene.state.agent().clone();
    exited.lifecycle = wire::Lifecycle::Exited as i32;
    exited.exit = Some(wire::IncarnationEnd::provider_exited(Some(1), None));
    scene.state.update(Msg::Entry(exited));
    let theme = Theme::dark(tui::ColorMode::TrueColor);
    for c in "Carry on from the failing command.".chars() {
        scene
            .view
            .key(&scene.state, KeyEvent::from(KeyCode::Char(c)), theme);
    }
    Scene::Chat(Box::new(scene))
}

/// The session after each frame of a recorded fixture, with the newest
/// item's time: caught up after the first frame, as a live chat is.
fn replayed(kind: Kind, fixture: &str) -> Vec<(SessionState, i64)> {
    replayed_as(kind, fixture, |_| {})
}

/// The same, each snapshot changed by `edit` on its way in: a recording
/// drawn as an agent that answered otherwise would be.
fn replayed_as(
    kind: Kind,
    fixture: &str,
    edit: impl Fn(&mut wire::Snapshot),
) -> Vec<(SessionState, i64)> {
    let dir = match kind {
        Kind::Claude => "claude",
        Kind::Acp => "acp",
        _ => "codex",
    };
    let path = source_tree::crate_dir!()
        .join("../interpret/fixtures")
        .join(dir)
        .join(format!("{fixture}.json"));
    let frames: Vec<Replayed> = match kind {
        Kind::Claude => replay::<Claude>(&path),
        Kind::Acp => replay::<Acp>(&path),
        _ => replay::<Codex>(&path),
    }
    .unwrap_or_else(|error| panic!("{dir}/{fixture}: {error}"));
    // An ACP agent is the program its fixture's spec names, offered by the
    // host under the name amux knows it by.
    let mut row = agent(kind);
    let mut providers = offered_providers();
    if kind == Kind::Acp {
        let text = std::fs::read_to_string(&path).expect("read above");
        let spec: serde_json::Value = serde_json::from_str(&text).expect("parsed above");
        let provider = spec["spec"]["provider"].as_str().unwrap_or_default();
        let name = wire::agents::name_or_id(provider);
        providers.push(offered(provider, name, Kind::Acp));
        row.provider = provider.to_owned();
    }
    let mut state = SessionState::new(row, tui::chat::layout::CAP as usize);
    state.update(Msg::Host(host_entry(providers)));
    state.update(Msg::Connection(Connection::Live));
    let mut committer = Committer::default();
    let mut out = Vec::new();
    let mut at = 0;
    for (index, frame) in frames.iter().enumerate() {
        if let Some(input) = &frame.input {
            state.update(Msg::Send(input.clone()));
        }
        for (id, verdict) in &frame.replies {
            state.update(Msg::Sent(id.clone(), InputOutcome::Reply(verdict.clone())));
        }
        for mut event in committer.commit(&frame.step) {
            if let Some(wire::session_event::Of::Snapshot(snapshot)) = &mut event.of {
                edit(snapshot);
            }
            state.update(Msg::Event(event));
        }
        if index == 0 {
            state.update(caught_up(committer.revision));
        }
        if let Some((hash, catalogue)) = &frame.catalogue {
            state.update(Msg::Catalogue {
                hash: hash.clone(),
                catalogue: catalogue.clone(),
            });
        }
        at = frame
            .step
            .items
            .iter()
            .map(|item| item.at_ms)
            .max()
            .unwrap_or(at)
            .max(at);
        out.push((state.clone(), at));
    }
    out
}

/// Three subagents a Claude started in one turn, recorded while
/// all three run: the parent's chat with them folded into one row, or
/// (`Some(n)`) the chat of the `n`th to start, at work, with its Stop.
fn subagents(sub: Option<usize>) -> Scene {
    let family = family(Kind::Claude, "recorded_subagents_parallel");
    let (parent, subs, fleet, now) = family
        .into_iter()
        .find(|(_, subs, fleet, _)| {
            subs.len() == 3
                && subs.iter().all(|sub| {
                    ui_view::opened_agent(fleet, &sub.agent().agent_id)
                        .is_some_and(|opened| opened.phase == PhaseView::Working)
                })
                && subs[0].transcript().len() > 1
        })
        .expect("recorded_subagents_parallel: three subagents at work");
    let state = match sub {
        Some(n) => subs[n].clone(),
        None => parent,
    };
    let mut view = ChatView::new(state.agent().agent_id.clone(), now);
    view.agents = ui_view::chat_agents(&state, &fleet);
    Scene::Chat(Box::new(ChatScene { view, state, now }))
}

/// A recorded family, frame by frame: the agent's own part of each step
/// filed under it, each provider subagent's under a session of its own
/// with its row in the fleet, made at its start, following its snapshots'
/// phases and ended with it, as the daemon files them.
fn family(kind: Kind, fixture: &str) -> Vec<(SessionState, Vec<SessionState>, FleetState, i64)> {
    let dir = match kind {
        Kind::Claude => "claude",
        _ => "codex",
    };
    let path = source_tree::crate_dir!()
        .join("../interpret/fixtures")
        .join(dir)
        .join(format!("{fixture}.json"));
    let frames: Vec<Replayed> = match kind {
        Kind::Claude => replay::<Claude>(&path),
        _ => replay::<Codex>(&path),
    }
    .unwrap_or_else(|error| panic!("{dir}/{fixture}: {error}"));
    let listed = |agent: &wire::Agent| {
        FleetMsg::Event(Box::new(wire::InventoryEvent {
            of: Some(wire::inventory_event::Of::Agent(agent.clone())),
        }))
    };
    let host = agent(kind);
    let mut state = SessionState::new(host.clone(), tui::chat::layout::CAP as usize);
    state.update(Msg::Connection(Connection::Live));
    let mut committer = Committer::default();
    let mut fleet = FleetState::new();
    fleet.update(listed(&host));
    let mut subs: Vec<(wire::Agent, SessionState, Committer)> = Vec::new();
    let mut out = Vec::new();
    let mut at = 0;
    for (index, frame) in frames.iter().enumerate() {
        if let Some(input) = &frame.input {
            state.update(Msg::Send(input.clone()));
        }
        for event in committer.commit(&frame.step) {
            state.update(Msg::Event(event));
        }
        if index == 0 {
            state.update(caught_up(committer.revision));
        }
        for part in &frame.step.agents {
            let known = subs
                .iter()
                .position(|(row, ..)| row.agent_id == part.agent_id);
            let at_sub = match (known, &part.start) {
                (Some(at), _) => at,
                (None, Some(start)) => {
                    let hex = interpret::to_hex(&part.agent_id);
                    let row = wire::Agent {
                        agent_id: part.agent_id.clone(),
                        host_id: host.host_id.clone(),
                        kind: kind as i32,
                        name: format!("sub-{}", &hex[..hex.len().min(8)]),
                        lifecycle: wire::Lifecycle::Live as i32,
                        status: Some(Box::new(wire::AgentStatus {
                            phase: wire::Phase::Working as i32,
                            title: Some(start.title.clone()).filter(|title| !title.is_empty()),
                            ..wire::AgentStatus::NONE
                        })),
                        incarnation: 1,
                        parent: Some(wire::AgentRef {
                            host_id: host.host_id.clone(),
                            agent_id: host.agent_id.clone(),
                        }),
                        native: Some(wire::NativeChild {
                            provider_child_id: start.provider_child_id.clone(),
                        }),
                        ..wire::Agent::default()
                    };
                    let mut sub = SessionState::new(row.clone(), tui::chat::layout::CAP as usize);
                    sub.update(Msg::Connection(Connection::Live));
                    sub.update(caught_up(0));
                    subs.push((row, sub, Committer::default()));
                    subs.len() - 1
                }
                (None, None) => continue,
            };
            let (row, sub, sub_committer) = &mut subs[at_sub];
            for event in sub_committer.commit_agent(part) {
                sub.update(Msg::Event(event));
            }
            if let Some(snapshot) = &part.snapshot {
                row.status_mut().phase = snapshot.phase() as i32;
            }
            if let Some(end) = &part.end {
                row.lifecycle = wire::Lifecycle::Exited as i32;
                row.exit = Some(end.clone());
            }
            sub.update(Msg::Entry(row.clone()));
            fleet.update(listed(row));
        }
        at = frame
            .step
            .items
            .iter()
            .chain(frame.step.agents.iter().flat_map(|part| &part.items))
            .map(|item| item.at_ms)
            .max()
            .unwrap_or(at)
            .max(at);
        let held = subs.iter().map(|(_, sub, _)| sub.clone()).collect();
        out.push((state.clone(), held, fleet.clone(), at));
    }
    out
}

/// Home with the local host and nothing on it.
fn first_run() -> HomeScene {
    use wire::inventory_event::Of;

    let mut fleet = FleetState::new();
    for of in [
        Of::Host(wire::HostEntry::trusted_host(
            b"desk".as_slice(),
            "desk",
            wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
        )),
        Of::CaughtUp(wire::CaughtUp { revision: 0 }),
    ] {
        fleet.update(FleetMsg::Event(Box::new(wire::InventoryEvent {
            of: Some(of),
        })));
    }
    fleet.update(FleetMsg::Connection(Connection::Live));
    HomeScene {
        home: tui::vocabulary::desk_home(),
        fleet,
        lines: Default::default(),
        now: 1_800_000_000_000,
    }
}

fn claude_offer() -> wire::Catalogue {
    let permission = |value: &str, display_name: &str| wire::OfferedPermission {
        value: value.into(),
        display_name: display_name.into(),
        ..Default::default()
    };
    wire::Catalogue {
        models: vec![
            wire::OfferedModel {
                value: "opus".into(),
                display_name: "Opus".into(),
                efforts: vec!["low".into(), "medium".into(), "high".into()],
                ..Default::default()
            },
            wire::OfferedModel {
                value: "sonnet".into(),
                display_name: "Sonnet".into(),
                efforts: vec!["low".into(), "medium".into(), "high".into()],
                ..Default::default()
            },
        ],
        permissions: vec![
            wire::OfferedPermission {
                normal: true,
                ..permission("default", "Ask")
            },
            permission("acceptEdits", "Accept edits"),
            permission("plan", "Plan"),
            wire::OfferedPermission {
                never_asks: true,
                ..permission("bypassPermissions", "Never ask")
            },
        ],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use tui::ColorMode;

    use super::*;

    /// The storybook is the list's terminal stories, by the list's names
    /// and in its order; a difference is named.
    #[test]
    fn the_stories_are_the_lists_terminal_stories_in_its_order() {
        let ours: Vec<&str> = all().iter().map(|story| story.id).collect();
        let listed: Vec<&str> = listed().map(|story| story.name.as_str()).collect();
        let missing: Vec<&&str> = listed.iter().filter(|name| !ours.contains(name)).collect();
        let unlisted: Vec<&&str> = ours.iter().filter(|id| !listed.contains(id)).collect();
        assert!(
            missing.is_empty() && unlisted.is_empty(),
            "tests/stories.json lists terminal stories the storybook lacks: {missing:?}; \
             the storybook has stories the list does not give the terminal: {unlisted:?}"
        );
        if let Some(at) = (0..ours.len()).find(|&at| ours[at] != listed[at]) {
            panic!(
                "story {} is {} in the storybook but {} in tests/stories.json",
                at + 1,
                ours[at],
                listed[at]
            );
        }
    }

    /// Every story draws at every size the storybook offers, in both
    /// shipped palettes; names are unique and each group is contiguous, so
    /// stepping by group visits every story once.
    #[test]
    fn every_story_draws_at_every_size() {
        let stories = all();
        let mut seen = std::collections::BTreeSet::new();
        let mut groups: Vec<&str> = Vec::new();
        for story in &stories {
            assert!(seen.insert(story.id), "{} is named twice", story.id);
            if groups.last() != Some(&story.group()) {
                assert!(
                    !groups.contains(&story.group()),
                    "{}'s group is split",
                    story.id
                );
                groups.push(story.group());
            }
            for (width, height) in [(80, 24), (110, 34), (60, 24), (200, 60)] {
                for theme in [
                    Theme::dark(ColorMode::TrueColor),
                    Theme::light(ColorMode::TrueColor),
                ] {
                    let mut scene = story.scene();
                    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                    terminal
                        .draw(|frame| scene.draw(frame, frame.area(), theme))
                        .unwrap();
                }
            }
        }
    }
}
