//! The tool window beside a chat: the tools to open in its tabs, the pages
//! of the agent's workspace, and its terminals.

use app_core::Act;
use app_core::feed::FeedAct;
use app_core::files::{FilesAct, FilesOf};
use app_core::kit::{Effect, Input, Offer, ProxySaid};
use app_core::previews::{NotLoaded, PageKind, PageProblem, PageTo, PageView, PreviewsAct};
use app_core::terminals::{
    TerminalCaptureOf, TerminalScreenView, TerminalSized, TerminalState, TerminalsAct,
    TerminalsView,
};
use app_desk::{DeskCore, DeskIntent, Shows, ToolsAct, ToolsView};
use app_test::TestApp;
use app_world::{Ask, Experiment, Step, Terminal, Tool, ToolClass, World, experiments};
use serde_json::json;
use ui_format::FileLink;
use wire::{ErrorCode, ErrorReason};

use crate::desk::{Desk, Screens};

/// What the agent's device runs in every story but one: its workspaces'
/// pages can be previewed, and it runs terminals.
const EVERYTHING: [&Experiment; 3] = [
    &experiments::WORKSPACES,
    &experiments::TUNNELS,
    &experiments::TERMINALS,
];

/// The port the proxy on the person's Mac listens on.
const PROXY_PORT: u16 = 49152;

pub fn write(screens: &Screens) {
    browser(screens);
    tools(screens);
    terminal_stories(screens);
}

// --- the world ---------------------------------------------------------------

/// The person at their Mac, with the chat open of an agent that runs on
/// build-box, which runs `running`, and works in `folder` there, with these
/// files in it. build-box's shells show nothing until a story prints their
/// prompt, so each draws a prompt of its own.
fn at_the_mac(running: &[&'static Experiment], name: &str, folder: &Folder) -> Desk {
    let mut w = World::new(1);
    let build_box = w.machine_running("build-box", running);
    let mac = w.machine("Ada's MacBook Pro");
    w.pair(build_box, mac);
    let at = folder.name;
    for (path, text) in folder.files {
        build_box.write(&format!("{at}/{path}"), text);
    }
    if let Some(branch) = folder.branch {
        build_box.repo(at);
        build_box.git(at, &["checkout", "--quiet", "-b", branch]);
    }
    build_box.terminals_start_silent();
    let agent = build_box.agent_in(name, &format!("~/{at}"));
    let mut desk = Desk::with(w, build_box, mac, agent);
    desk.go(DeskIntent::OpenChat(desk.chat.clone()));
    desk
}

/// A folder of build-box's: a repository on `branch`, where there is one.
struct Folder<'a> {
    name: &'a str,
    files: &'a [(&'a str, &'a str)],
    branch: Option<&'a str>,
}

fn bash(command: &str, output: &str) -> Step {
    Step::Tool(bash_tool(command, output))
}

fn bash_tool(command: &str, output: &str) -> Tool {
    let mut tool = Tool {
        name: Some("Bash".to_owned()),
        class: ToolClass::Consequential,
        input: Some(json!({ "command": command })),
        outcome: Default::default(),
        wait_for: None,
    };
    tool.outcome.output = output.to_owned();
    tool
}

fn text(words: &str) -> Step {
    Step::Text {
        chunks: vec![words.to_owned()],
    }
}

fn tool(desk: &mut Desk, act: ToolsAct) {
    desk.go(DeskIntent::Tools(desk.chat.clone(), act));
}

fn tools_view(desk: &Desk) -> &ToolsView {
    let tools = desk.app.screen().frame.tools.as_ref();
    tools.expect("a chat is on screen")
}

fn front(desk: &Desk) -> Option<Shows> {
    let tabs = &tools_view(desk).tabs;
    tabs.iter()
        .find(|tab| tab.front)
        .map(|tab| tab.shows.clone())
}

fn tabs(desk: &Desk) -> Vec<Shows> {
    let tabs = tools_view(desk).tabs.iter();
    tabs.map(|tab| tab.shows.clone()).collect()
}

// --- the relay flake: a repository with a change to review ------------------

const RECONNECT_BEFORE: &str = "use relay::test::{Relay, link};

#[tokio::test]
async fn reconnect_after_cut() {
    let relay = Relay::start().await;
    let link = link(&relay).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    relay.cut(&link);
    assert!(link.reconnected().await);
}
";

const RECONNECT_AFTER: &str = "use relay::test::{Relay, link};

#[tokio::test]
async fn reconnect_after_cut() {
    let relay = Relay::start().await;
    let link = link(&relay).await;
    // The hello must be acknowledged before the cut, or the reconnect
    // races the first handshake.
    link.settled().await;
    relay.cut(&link);
    assert!(link.reconnected().await);
}
";

/// The agent that found why the relay test fails now and then, after the
/// turn in which it changed the test.
fn relay_flake(running: &[&'static Experiment]) -> Desk {
    let test = "crates/relay/tests/reconnect.rs";
    let amux = Folder {
        name: "amux",
        files: &[(test, RECONNECT_BEFORE)],
        branch: Some("relay-flake"),
    };
    let mut desk = at_the_mac(running, "relay-flake", &amux);
    desk.say("The relay test fails about one run in twenty on CI. Can you find out why?");
    desk.studio.write(&format!("amux/{test}"), RECONNECT_AFTER);
    desk.agent_does(&[
        text("I'll start with the test and the last few CI logs."),
        bash(
            "cargo nextest run -p relay reconnect --retries 0",
            "        PASS [   0.412s] relay::reconnect\n     \
             Summary [   1.204s] 4 tests run: 4 passed\n",
        ),
        text(
            "Found it. The test cuts the link **before the relay has acknowledged the hello**, \
             so on a slow runner the reconnect races the first handshake.\n\n\
             - `reconnect_after_cut` sleeps 50 ms instead of waiting for the link to settle\n\
             - on CI the hello takes up to 80 ms\n\n\
             The fix is to wait on the settled event:\n\n\
             ```rust\nlink.settled().await;\nrelay.cut(&link);\n```",
        ),
        Step::TurnEnd,
    ]);
    desk
}

// --- pages -------------------------------------------------------------------

const ORDERS: &str = "<!doctype html>
<html><head><meta charset=\"utf-8\"><title>Orders · Juniper</title>
<link rel=\"stylesheet\" href=\"/style.css\"></head>
<body>
<header><b>Juniper</b><nav><a class=\"on\">Orders</a><a>Customers</a><a>Stock</a></nav></header>
<main><h1>Orders</h1><p class=\"sub\">This week, across every shop.</p></main>
</body></html>
";

const REPORT: &str = "<!doctype html>
<html><head><meta charset=\"utf-8\"><title>Why the totals lagged</title>
<link rel=\"stylesheet\" href=\"style.css\"></head>
<body>
<img src=\"logo.svg\" alt=\"Juniper\">
<h1>Why the totals lagged</h1>
<p>The orders page read its totals from a cache kept for a week. They now
refresh with every order placed.</p>
</body></html>
";

const STYLE: &str = "body { font: 14px -apple-system, system-ui, sans-serif; margin: 24px; }\n";

const LOGO: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\">\
<circle cx=\"12\" cy=\"12\" r=\"10\" fill=\"#3a7\"/></svg>\n";

/// The agent that fixed the orders page, its dev server running on
/// build-box, which serves its pages.
fn orders(running: &[&'static Experiment]) -> Desk {
    let site = Folder {
        name: "site",
        files: &[
            ("index.html", ORDERS),
            ("report.html", REPORT),
            ("style.css", STYLE),
            ("logo.svg", LOGO),
        ],
        branch: None,
    };
    let mut desk = at_the_mac(running, "fix-orders", &site);
    desk.say("The orders page shows last week's totals. Can you find out why?");
    desk.agent_does(&[
        text("I'll start the dev server and look at the page."),
        bash(
            "npm run dev",
            "  VITE v5.4.2  ready in 312 ms\n\n  ➜  Local:   http://localhost:5173/\n",
        ),
        text(
            "Found it: the totals were read from a cache kept for a week. They now refresh \
             with every order placed, and I wrote it up in `report.html`.\n\n\
             The page is up at http://localhost:5173/orders",
        ),
        Step::TurnEnd,
    ]);
    desk.app.effects();
    desk
}

/// The page whose tab is in front.
fn page(desk: &Desk) -> &PageView {
    let Some(Shows::Page(id)) = front(desk) else {
        panic!("a page is in front: {:?}", front(desk));
    };
    let pane = &desk.app.screen().chats[&desk.chat];
    let previews = pane.previews.as_ref().expect("pages are shown");
    let page = previews.pages.iter().find(|page| page.id == id);
    page.expect("it is there")
}

/// Presses a link in the chat.
fn follow(desk: &mut Desk, url: &str) {
    desk.go(Act::Feed(desk.chat.clone(), FeedAct::Link(url.to_owned())));
}

fn web(desk: &mut Desk, act: PreviewsAct) {
    desk.go(Act::Previews(desk.chat.clone(), act));
}

fn proxy_says(desk: &mut Desk, proxy: u64, said: ProxySaid) {
    desk.app.step(Input::Proxy { proxy, said });
    desk.w.settle();
}

/// The proxy opened last, which the Mac has listening now.
fn listening(desk: &mut Desk) -> u64 {
    let effects = desk.app.effects();
    let opened = effects.iter().rev().find_map(|effect| match effect {
        Effect::OpenProxy { proxy, .. } => Some(*proxy),
        _ => None,
    });
    let proxy = opened.expect("a proxy was opened");
    proxy_says(desk, proxy, ProxySaid::Listening(PROXY_PORT));
    proxy
}

fn going_to(desk: &Desk) -> String {
    match page(desk).go.as_ref().map(|go| go.to.clone()) {
        Some(PageTo::Address(url)) => url,
        other => panic!("it goes to an address: {other:?}"),
    }
}

/// The web view loads where the page in front goes.
fn loads(desk: &mut Desk) {
    let url = going_to(desk);
    let page = page(desk).id;
    web(desk, PreviewsAct::Started { page });
    web(desk, PreviewsAct::At { page, url });
    web(desk, PreviewsAct::Loaded { page });
}

/// A page of the workspace opened from a link in the chat, loaded.
fn on_a_page(desk: &mut Desk, path: &str) {
    follow(desk, &format!("http://localhost:5173{path}"));
    listening(desk);
    loads(desk);
}

/// A page whose connection to build-box failed, refused for this reason or
/// never carried there, written once it says `problem` of the workspace's
/// name.
fn failed_page(
    screens: &Screens,
    name: &str,
    refused: Option<wire::Error>,
    problem: fn(&str) -> PageProblem,
) {
    let mut desk = orders(&EVERYTHING);
    follow(&mut desk, "http://localhost:5173/orders");
    let proxy = listening(&mut desk);
    let url = going_to(&desk);
    let host = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split([':', '/']).next());
    let host = host.expect("the workspace's name").to_owned();
    let failed = ProxySaid::Failed {
        host: host.clone(),
        port: 5173,
        refused,
    };
    proxy_says(&mut desk, proxy, failed);
    let page_id = page(&desk).id;
    web(&mut desk, PreviewsAct::Started { page: page_id });
    let why = NotLoaded::Failed("Could not connect to the server.".to_owned());
    let url = Some(url);
    web(
        &mut desk,
        PreviewsAct::NotLoaded {
            page: page_id,
            url,
            why,
        },
    );
    assert_eq!(page(&desk).failure, Some(problem(&host)), "{name}");
    desk.write(screens, name);
}

fn refused(code: ErrorCode, said: &str) -> Option<wire::Error> {
    Some(wire::Error::new(code, said))
}

fn browser(screens: &Screens) {
    let mut desk = orders(&EVERYTHING);
    on_a_page(&mut desk, "/orders");
    assert_eq!(page(&desk).address, "localhost:5173/orders");
    let kind = &page(&desk).kind;
    let preview = matches!(
        kind,
        PageKind::Preview {
            port: Some(PROXY_PORT),
            ..
        }
    );
    assert!(preview, "{kind:?}");
    desk.write(screens, "browser.page");

    // The page calls an API at a literal loopback address, which from this
    // Mac would reach the Mac itself.
    let page_id = page(&desk).id;
    let address = "127.0.0.1:8000".to_owned();
    web(
        &mut desk,
        PreviewsAct::Called {
            page: page_id,
            address,
        },
    );
    assert_eq!(page(&desk).notice.as_deref(), Some("127.0.0.1:8000"));
    desk.write(screens, "browser.notice");

    let mut desk = orders(&EVERYTHING);
    let link = FileLink::whole("report.html");
    let open = FilesAct::Open { link, aside: false };
    desk.go(Act::Files(FilesOf::Agent(desk.chat.clone()), open));
    assert!(matches!(page(&desk).kind, PageKind::File { .. }));
    assert_eq!(page(&desk).address, "report.html");
    desk.write(screens, "browser.file");

    failed_page(
        screens,
        "browser.nothing-listening",
        refused(ErrorCode::FailedPrecondition, "connection refused"),
        |_| PageProblem::NothingListening { port: 5173 },
    );
    failed_page(screens, "browser.unreachable", None, |_| {
        PageProblem::Unreachable
    });
    let lapsed = wire::Error::because(ErrorReason::PaymentRequired, "a plan is needed");
    failed_page(screens, "browser.plan-lapsed", Some(lapsed), |_| {
        PageProblem::PlanLapsed
    });
    failed_page(
        screens,
        "browser.tunnels-off",
        refused(ErrorCode::Unimplemented, "tunnels are off"),
        |_| PageProblem::TunnelsOff,
    );
    failed_page(
        screens,
        "browser.not-the-device",
        refused(ErrorCode::PermissionDenied, "not this device"),
        |host| PageProblem::NotTheDevice {
            address: format!("{host}:5173"),
        },
    );
    failed_page(
        screens,
        "browser.failed",
        refused(ErrorCode::Internal, "connection reset by peer"),
        |host| PageProblem::Refused {
            address: format!("{host}:5173"),
            said: "connection reset by peer".to_owned(),
        },
    );

    let mut desk = orders(&EVERYTHING);
    tool(&mut desk, ToolsAct::Browser);
    assert_eq!(page(&desk).go, None);
    assert_eq!(page(&desk).address, "");
    desk.write(screens, "browser.blank");
}

// --- the tools ---------------------------------------------------------------

/// A shell somebody started on build-box in the agent's folder, at work.
fn started_there(desk: &mut Desk, command: &str) {
    let shell = desk.studio.starts_terminal(&desk.agent);
    shell.prints(PROMPT);
    runs(desk, shell, command, &[]);
}

fn tools(screens: &Screens) {
    let mut desk = relay_flake(&EVERYTHING);
    tool(&mut desk, ToolsAct::Toggle);
    assert_eq!(tabs(&desk), [Shows::Choosing]);
    assert!(matches!(tools_view(&desk).previews, Offer::Ready(_)));
    desk.write(screens, "tools.page");

    let mut desk = relay_flake(&[&experiments::WORKSPACES, &experiments::TERMINALS]);
    tool(&mut desk, ToolsAct::Toggle);
    assert_eq!(tabs(&desk), [Shows::Choosing]);
    assert!(matches!(tools_view(&desk).previews, Offer::Disabled(_)));
    desk.write(screens, "tools.page-no-browser");

    let mut desk = relay_flake(&EVERYTHING);
    started_there(&mut desk, "npm run dev");
    started_there(&mut desk, "cargo watch -x check");
    tool(&mut desk, ToolsAct::Open(Shows::Review));
    tool(&mut desk, ToolsAct::NewTab);
    assert_eq!(tabs(&desk), [Shows::Review, Shows::Choosing]);
    assert_eq!(terminals(&desk).shells.len(), 2);
    desk.write(screens, "tools.new-tab");

    let mut desk = orders(&EVERYTHING);
    tool(&mut desk, ToolsAct::Open(Shows::Files));
    on_a_page(&mut desk, "/");
    let paths = [
        "/orders",
        "/customers",
        "/stock",
        "/orders/4821",
        "/returns",
        "/settings",
        "/login",
        "/admin",
    ];
    for path in paths {
        follow(&mut desk, &format!("http://localhost:5173{path}"));
        loads(&mut desk);
    }
    let pages = tabs(&desk);
    let pages = pages.iter().filter(|shows| matches!(shows, Shows::Page(_)));
    assert_eq!(pages.count(), 9);
    assert_eq!(tabs(&desk)[0], Shows::Files);
    desk.write(screens, "tools.tabs-crowded");

    // The tools have the window when the agent asks: its question brings
    // the chat back, and the person gives the tools the window again.
    let mut desk = relay_flake(&EVERYTHING);
    let (_, shell) = open_terminal(&mut desk);
    shell.prints(PROMPT);
    drawn(&mut desk);
    tool(&mut desk, ToolsAct::Open(Shows::Review));
    tool(&mut desk, ToolsAct::Wide(true));
    desk.say("Push it, and open a pull request.");
    let push = bash_tool("git push -u origin relay-flake", "");
    let asks = [
        text("Pushing the branch first."),
        Step::Ask(Ask::Permission(push)),
    ];
    desk.agent_does(&asks);
    assert!(!tools_view(&desk).wide, "the question brings the chat back");
    tool(&mut desk, ToolsAct::Wide(true));
    assert!(tools_view(&desk).wide);
    assert_eq!(front(&desk), Some(Shows::Review));
    desk.write(screens, "tools.wide-needs-you");
}

// --- terminals ---------------------------------------------------------------

/// The prompt of a shell with amux's integration, in the repository's
/// branch, marked as the shell marks it.
const PROMPT: &str = "\x1b]133;A\x07\x1b[1;34mamux\x1b[0m \x1b[35mmellow-trout\x1b[0m \
                      \x1b[32m❯\x1b[0m \x1b]133;B\x07";

/// The same, drawn in powerline segments.
const POWERLINE: &str = "\x1b]133;A\x07\x1b[44;30m ~/src/site \x1b[42;34m\u{e0b0}\x1b[30m \
                         main \x1b[0m\x1b[32m\u{e0b0}\x1b[0m \x1b]133;B\x07";

const END: &str = "\x1b[0m";

fn red(text: &str) -> String {
    format!("\x1b[31m{text}{END}")
}

fn green(text: &str) -> String {
    format!("\x1b[32m{text}{END}")
}

fn yellow(text: &str) -> String {
    format!("\x1b[33m{text}{END}")
}

fn blue(text: &str) -> String {
    format!("\x1b[34m{text}{END}")
}

fn faint(text: &str) -> String {
    format!("\x1b[2m{text}{END}")
}

fn bold(text: &str) -> String {
    format!("\x1b[1m{text}{END}")
}

fn inverse(text: &str) -> String {
    format!("\x1b[7m{text}{END}")
}

fn terminals(desk: &Desk) -> &TerminalsView {
    let pane = &desk.app.screen().chats[&desk.chat];
    pane.terminals.as_ref().expect("terminals are shown")
}

fn terminal_screen(desk: &Desk) -> &TerminalScreenView {
    let screen = terminals(desk).screen.as_ref();
    screen.expect("a terminal is on screen")
}

/// Lets what is ready happen, the Mac draw what it was told, and the
/// shells' list hear of it: a terminal tells the list a moment later.
fn drawn(desk: &mut Desk) {
    desk.w.settle();
    desk.w.advance(300);
}

/// Opens a terminal beside the chat, drawn 80 by 24: its view, and the
/// shell on build-box, which has yet to show its prompt.
fn open_terminal(desk: &mut Desk) -> (u64, Terminal) {
    let view = open_view(desk);
    let shell = desk.studio.terminals().last().copied();
    (view, shell.expect("a shell runs"))
}

/// The same, whether or not a shell could be started for it.
fn open_view(desk: &mut Desk) -> u64 {
    tool(desk, ToolsAct::Terminal);
    let Some(Shows::Terminal(view)) = front(desk) else {
        panic!("a terminal in front: {:?}", front(desk));
    };
    let sized = TerminalsAct::Sized {
        view,
        cols: 80,
        rows: 24,
    };
    desk.go(Act::Terminals(desk.chat.clone(), sized));
    drawn(desk);
    view
}

/// The shell runs `command`, which prints `output` a line at a time and
/// ends with `status` after `ms`; then `prompt` is back.
fn ran(
    desk: &mut Desk,
    shell: Terminal,
    prompt: &str,
    command: &str,
    output: &[String],
    ended: (i32, i64),
) {
    let (status, ms) = ended;
    runs(desk, shell, command, output);
    desk.w.advance(ms);
    shell.prints(&format!("\x1b]133;D;{status}\x07{prompt}"));
    drawn(desk);
}

/// The same, still at work.
fn runs(desk: &mut Desk, shell: Terminal, command: &str, output: &[String]) {
    shell.runs(command);
    for line in output {
        shell.prints(&format!("{line}\r\n"));
    }
    drawn(desk);
}

/// A terminal after `git status`, with the next command half typed.
fn idle(desk: &mut Desk) {
    let (_, shell) = open_terminal(desk);
    shell.prints(PROMPT);
    let status = [
        format!(
            "## {}...{} [ahead {}]",
            green("mellow-trout"),
            red("origin/main"),
            green("3")
        ),
        format!(" {} crates/node/src/terminals.rs", red("M")),
        format!(" {} docs/TERMINALS.md", red("M")),
        format!("{} crates/terminal/src/host.rs", red("??")),
    ];
    ran(desk, shell, PROMPT, "git status -sb", &status, (0, 180));
    shell.prints("git commit -am \x1b[90m'Keep a terminal'\x1b[0m");
    drawn(desk);
}

/// A terminal after two commands, the second of which failed.
fn failed(desk: &mut Desk) -> u64 {
    let (view, shell) = open_terminal(desk);
    shell.prints(PROMPT);
    let listed = [
        format!(
            "{}   {}       {}  {}",
            blue("agent-dir"),
            blue("client"),
            blue("ghostty-vt"),
            blue("terminal")
        ),
        format!(
            "{} {}  {}        {}",
            blue("app-runtime"),
            blue("daemon-core"),
            blue("node"),
            blue("wire")
        ),
    ];
    ran(desk, shell, PROMPT, "ls crates", &listed, (0, 12));
    let test = [
        bold("running 12 tests"),
        format!(
            "test host::a_new_view_gets_the_whole_screen ... {}",
            green("ok")
        ),
        format!("test host::acks_pace_the_frames ... {}", green("ok")),
        format!(
            "test host::a_slow_view_is_sent_fewer_frames ... {}",
            red("FAILED")
        ),
        String::new(),
        bold("failures:"),
        String::new(),
        "---- host::a_slow_view_is_sent_fewer_frames stdout ----".to_owned(),
        "thread 'host::a_slow_view_is_sent_fewer_frames' panicked at".to_owned(),
        "crates/terminal/tests/host.rs:212:5:".to_owned(),
        "assertion `left < right` failed: 41 frames for 40 lines".to_owned(),
        "  left: 41".to_owned(),
        " right: 40".to_owned(),
        String::new(),
        format!(
            "test result: {}. 11 passed; 1 failed; finished in 41.90s",
            red("FAILED")
        ),
    ];
    let command = "cargo test -p terminal";
    ran(desk, shell, PROMPT, command, &test, (101, 41_900));
    view
}

/// A build under way.
fn running(desk: &mut Desk) {
    let (_, shell) = open_terminal(desk);
    shell.prints(PROMPT);
    let compiling = |what: &str| {
        let at = format!("(/Users/ada/src/amux/crates/{what})");
        format!("   \x1b[1;32mCompiling{END} {what} v0.10.6 {at}")
    };
    let build = [
        compiling("wire"),
        compiling("ghostty-vt"),
        compiling("terminal"),
        format!(
            "    \x1b[1;32mBuilding{END} [=====================>     ] 412/506: node, terminal"
        ),
    ];
    runs(desk, shell, "cargo test --workspace", &build);
}

/// How many cells `text` takes, its escapes left out.
fn cells(text: &str) -> usize {
    let mut count = 0;
    let mut escaped = false;
    for character in text.chars() {
        match (escaped, character) {
            (false, '\x1b') => escaped = true,
            (true, 'm') => escaped = false,
            (true, _) => {}
            (false, _) => count += 1,
        }
    }
    count
}

/// A program that draws the whole screen in box-drawing characters.
fn full_screen(desk: &mut Desk) {
    let (_, shell) = open_terminal(desk);
    shell.prints(PROMPT);
    runs(desk, shell, "lazygit", &[]);
    let width = 64;
    let left = 24;
    let right = width - left - 4;
    let rule = |count: usize| "─".repeat(count);
    let side = |text: &str, pad: usize| {
        let room = " ".repeat(pad.saturating_sub(cells(text)));
        format!("│ {text}{room}│")
    };
    let branches = [
        inverse(" main                  "),
        format!("  {} mellow-trout", green("✓")),
        "  feature/relay".to_owned(),
        "  fix/launch-crash".to_owned(),
        String::new(),
        faint("stash (2)"),
        String::new(),
    ];
    let commits = [
        format!("{} 33da5bf Restart into an update", yellow("●")),
        "│".to_owned(),
        format!("{} 901750a Same, for the Mac app", yellow("●")),
        "│\\".to_owned(),
        format!("│ {} 29f14ac Make markdown read well", yellow("●")),
        "│/".to_owned(),
        format!("{} f42c11b Make markdown read well", yellow("●")),
    ];
    let branches_title = bold("Branches");
    let main_title = bold("main");
    let top = format!(
        "╭─ {branches_title} {}┬─ {main_title} {}╮",
        rule(left - 10),
        rule(right - 6)
    );
    let mut screen = vec![top];
    for (branch, commit) in branches.iter().zip(&commits) {
        let commit = side(commit, right);
        screen.push(format!("{}{}", side(branch, left), &commit["│".len()..]));
    }
    screen.push(format!("├{}┴{}┤", rule(left + 1), rule(right + 1)));
    let meters = format!(
        "{} ▁▂▃▅▇█▆▄▃▂  {} ███████▌        {} ░░▒▒▓▓██",
        blue("CPU"),
        blue("MEM"),
        blue("NET")
    );
    screen.push(side(&meters, width - 2));
    screen.push(format!("╰{}╯", rule(width - 1)));
    screen.push(format!(
        " {} quit  {} move  {} checkout",
        inverse(" q "),
        inverse(" ↑↓ "),
        inverse(" ⏎ ")
    ));
    // Into the alternate screen, taking the mouse, with the cursor hidden.
    let drawing = screen.join("\r\n");
    shell.prints(&format!("\x1b[?1049h\x1b[?1000h\x1b[?25l\x1b[H{drawing}"));
    drawn(desk);
}

/// A build, at a prompt drawn in powerline segments.
fn powerline(desk: &mut Desk) {
    let (_, shell) = open_terminal(desk);
    shell.prints(POWERLINE);
    let build = [
        String::new(),
        "> site@2.4.0 build".to_owned(),
        "> vite build".to_owned(),
        String::new(),
        format!("{} 182 modules transformed.", green("✓")),
        format!("dist/index.html   {}", bold("0.46 kB")),
    ];
    ran(desk, shell, POWERLINE, "npm run build", &build, (0, 4_200));
}

/// Every named colour and style a cell can have, wide characters and box
/// drawing.
fn palette(desk: &mut Desk) {
    let (_, shell) = open_terminal(desk);
    shell.prints(PROMPT);
    let named = |bright: usize| {
        let colour = |n: usize| {
            let code = bright * 60 + 30 + n;
            format!("\x1b[{code}m colour{} {END}", n + bright * 8)
        };
        (0..8).map(colour).collect::<String>()
    };
    let cubes = |range: std::ops::Range<usize>, cell: &str| {
        let one = |n: usize| format!("\x1b[48;5;{n}m{cell}{END}");
        range.map(one).collect::<String>()
    };
    let mut every = vec![
        named(0),
        named(1),
        format!("{} {}", cubes(0..16, "  "), cubes(16..52, " ")),
        format!(
            "{}  \x1b[3mitalic{END}  {}  {}  \x1b[9mstruck{END}",
            bold("bold"),
            faint("faint"),
            inverse("inverse")
        ),
        format!(
            "\x1b[4msingle{END}  \x1b[4:2mdouble{END}  \x1b[4:3mcurly{END}  \
             \x1b[4:4mdotted{END}  \x1b[4:5mdashed{END}"
        ),
        "wide: 日本語 한국어 🚀 ok".to_owned(),
        format!(
            "light \x1b[38;2;255;255;150mhard-coded pale yellow{END}, \
             dark \x1b[38;2;20;20;60mhard-coded navy{END}"
        ),
    ];
    let boxes = [
        "┌─┬─┐ ╔═╦═╗ ┏━┳━┓ ╭─╮ ╒═╤═╕ ╓─╥─╖ ┄┄┄ ╱╲╳",
        "│ │ │ ║ ║ ║ ┃ ┃ ┃ │ │ │ │ │ ║ ║ ║ ┆ ┆",
        "├─┼─┤ ╠═╬═╣ ┣━╋━┫ ╰─╯ ╞═╪═╡ ╟─╫─╢ ▀▄█▌▐░▒▓",
        "└─┴─┘ ╚═╩═╝ ┗━┻━┛     ╘═╧═╛ ╙─╨─╜ ▖▗▘▙▚▛▜▝▞▟",
    ];
    every.extend(boxes.map(str::to_owned));
    ran(desk, shell, PROMPT, "./colours", &every, (0, 30));
}

/// Another window, on build-box itself, opens the same terminal narrower,
/// and the shell takes its size. It has to stay open for the shell to keep
/// that size.
fn sized_there(desk: &mut Desk) -> TestApp<DeskCore> {
    let mut other = desk.w.attach::<DeskCore>(desk.studio);
    let chat = desk.studio.chat(&desk.agent);
    other.press_stale(DeskIntent::OpenChat(chat.clone()));
    desk.w.settle();
    other.press_stale(Act::Terminals(chat.clone(), TerminalsAct::Open));
    desk.w.settle();
    let theirs = other.screen().chats[&chat].terminals.clone();
    let theirs = theirs.and_then(|it| it.screen).expect("a terminal there");
    let sized = TerminalsAct::Sized {
        view: theirs.view,
        cols: 46,
        rows: 24,
    };
    other.press_stale(Act::Terminals(chat, sized));
    desk.w.advance(300);
    other
}

fn terminal_stories(screens: &Screens) {
    let mut desk = relay_flake(&EVERYTHING);
    idle(&mut desk);
    assert_eq!(terminal_screen(&desk).state, TerminalState::Live);
    desk.write(screens, "terminal.idle");

    let mut desk = relay_flake(&EVERYTHING);
    running(&mut desk);
    assert_eq!(terminals(&desk).shells[0].command, "cargo test --workspace");
    desk.write(screens, "terminal.running");
    let _there = sized_there(&mut desk);
    let TerminalSized::For { take, .. } = &terminal_screen(&desk).sized else {
        panic!("sized elsewhere: {:?}", terminal_screen(&desk).sized);
    };
    assert!(matches!(take, Offer::Ready(_)));
    desk.write(screens, "terminal.sized-elsewhere");

    let mut desk = relay_flake(&EVERYTHING);
    let view = failed(&mut desk);
    assert_eq!(terminals(&desk).shells[0].exit_code, Some(101));
    desk.write(screens, "terminal.failed");

    // The failed command, sent into the chat, and what the agent made of
    // it.
    let pane = &desk.app.screen().chats[&desk.chat];
    let marked = pane.terminal.iter().find(|line| {
        let mark = line.mark.as_ref();
        mark.is_some_and(|mark| mark.command == "cargo test -p terminal")
    });
    let row = marked.expect("the command is marked").row;
    let send = TerminalsAct::Send {
        view,
        of: TerminalCaptureOf::Command { row },
    };
    desk.go(Act::Terminals(desk.chat.clone(), send));
    let chips = |desk: &Desk| desk.app.screen().chats[&desk.chat].composer.chips.len();
    assert_eq!(chips(&desk), 1);
    desk.say("Why does this fail?");
    desk.agent_does(&[
        text(
            "The view acknowledges a frame before it has drawn it, so one more arrives than \
             it has lines.",
        ),
        Step::TurnEnd,
    ]);
    assert_eq!(chips(&desk), 0, "it was sent");
    desk.write(screens, "terminal.sent");

    let mut desk = relay_flake(&EVERYTHING);
    failed(&mut desk);
    let (studio, here) = (desk.studio, desk.here);
    desk.w.cut(studio, here);
    drawn(&mut desk);
    assert_eq!(terminal_screen(&desk).state, TerminalState::Lost);
    desk.write(screens, "terminal.reconnecting");

    // A shell that nothing marks a prompt of, told to exit: as it never
    // stood at a prompt the app knew of, its tab stays, with its last
    // screen.
    let mut desk = relay_flake(&EVERYTHING);
    let (_, shell) = open_terminal(&mut desk);
    shell.prints("\x1b[1;34mamux\x1b[0m \x1b[35mmellow-trout\x1b[0m \x1b[32m❯\x1b[0m exit\r\n");
    shell.exits(0);
    drawn(&mut desk);
    let screen = terminal_screen(&desk);
    assert_eq!(screen.state, TerminalState::Ended { exit_code: Some(0) });
    assert!(matches!(screen.new, Offer::Ready(_)));
    desk.write(screens, "terminal.exited");

    let mut desk = relay_flake(&EVERYTHING);
    full_screen(&mut desk);
    assert!(terminal_screen(&desk).alt_screen);
    desk.write(screens, "terminal.full-screen");

    let mut desk = relay_flake(&EVERYTHING);
    powerline(&mut desk);
    assert_eq!(terminals(&desk).shells[0].exit_code, Some(0));
    desk.write(screens, "terminal.powerline");

    let mut desk = relay_flake(&EVERYTHING);
    palette(&mut desk);
    assert_eq!(terminals(&desk).shells[0].command, "./colours");
    desk.write(screens, "terminal.palette");

    let mut desk = relay_flake(&EVERYTHING);
    let cannot = Some("no such file /bin/fish");
    desk.studio.fails_to_start_terminals(cannot);
    open_view(&mut desk);
    let state = &terminal_screen(&desk).state;
    assert!(matches!(state, TerminalState::Failed { .. }), "{state:?}");
    assert!(matches!(terminal_screen(&desk).try_again, Offer::Ready(_)));
    desk.write(screens, "terminal.unavailable");
}
