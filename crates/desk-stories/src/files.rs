//! Files beside a chat, Go to File over it, and a device's own files over
//! the Devices part.

use std::fs;
use std::path::Path;

use app_core::files::{FileShows, FilesAct, FilesOf, FilesPane, Finder, Listing};
use app_core::kit::Kind;
use app_core::{Act, FieldId, Offer, Page};
use app_desk::{CodeStep, DeskIntent, Rail, Shows, ToolsAct};
use app_world::{Machine, World};
use ui_state::AgentKey;
use app_core::{FilesProblem, FolderRowOf};
use ui_format::FileLink;
use wire::ByteKey;

use crate::desk::{Desk, Screens};

/// The file the agent fixed, which most of the screens open.
const LINK: &str = "crates/relay/src/link.rs";

pub fn write(screens: &Screens) {
    let write = |name: &str, desk: &Desk| desk.write(screens, name);

    // The folders before the device has answered for them.
    let mut desk = relay();
    let held = desk.w.hold_reply(&desk.app, Kind::ListFolder, desk.studio);
    desk.app
        .press_stale(tools(&desk, ToolsAct::Open(Shows::Files)));
    desk.w.until_held(&held);
    assert!(
        rows(&desk).iter().all(|row| row == "Loading"),
        "{:?}",
        rows(&desk)
    );
    write("files.loading", &desk);
    desk.w.release(held);
    desk.w.settle();

    for folder in [
        "crates",
        "crates/relay",
        "crates/relay/src",
        "crates/relay/tests",
    ] {
        let path = at(&desk, &format!("src/amux/{folder}"));
        files(&mut desk, FilesAct::Toggle(path));
    }
    let tree = rows(&desk);
    assert!(
        tree.iter().any(|row| row.starts_with("      link.rs +")),
        "{tree:?}"
    );
    write("files.tree", &desk);

    go(&mut desk, ToolsAct::Find);
    search(&mut desk, &Finder::In(Listing::Tree), "hello");
    let found = &pane(&desk).finds[0].found;
    assert!(
        !found.files.is_empty() && !found.text.is_empty(),
        "{found:?}"
    );
    write("files.search", &desk);
    search(&mut desk, &Finder::In(Listing::Tree), "timeoutt");
    let found = &pane(&desk).finds[0].found;
    assert!(found.files.is_empty() && found.text.is_empty() && !found.searching);
    write("files.nothing-found", &desk);
    let close = pane(&desk).finds[0].close.clone();
    press(&mut desk, &close);

    // Named by the agent, in a tab by itself.
    open(&mut desk, lines(LINK, 36, 36), true);
    let id = pane(&desk).open[0].id;
    assert_eq!(front(&desk), Shows::File(id));
    write("file.page", &desk);
    let tab = tab_of(&desk, &Shows::File(id));
    go(&mut desk, ToolsAct::Close(tab));

    open(&mut desk, lines(LINK, 36, 36), false);
    assert_eq!(front(&desk), Shows::Files);
    assert!(matches!(pane(&desk).open[0].shows, FileShows::Lines(_)));
    write("files.floating", &desk);

    // The largest size but one, with the tool window over the chat.
    go(&mut desk, ToolsAct::Wide(true));
    for _ in 0..13 {
        desk.go(DeskIntent::Code(CodeStep::Larger));
    }
    let frame = &desk.app.screen().frame;
    assert_eq!(frame.code_size, 27);
    assert!(
        frame.menu.larger.ready().is_some(),
        "one size larger is left"
    );
    write("files.large-text", &desk);
    desk.go(DeskIntent::Code(CodeStep::Usual));

    open(&mut desk, lines(LINK, 44, 47), false);
    go(&mut desk, ToolsAct::Find);
    search(&mut desk, &Finder::In(Listing::Tree), "link");
    let found = &pane(&desk).finds[0].found;
    assert!(
        !found.files.is_empty() && !found.text.is_empty(),
        "{found:?}"
    );
    let tools = desk.app.screen().frame.tools.as_ref();
    assert!(tools.is_some_and(|tools| tools.wide));
    write("files.full", &desk);
    let close = pane(&desk).finds[0].close.clone();
    press(&mut desk, &close);

    open(&mut desk, FileLink::whole("docs/RELAY.md"), false);
    let file = &pane(&desk).open[0];
    assert!(matches!(file.shows, FileShows::Prose(_)) && file.turn.ready().is_some());
    write("files.markdown", &desk);
    go(&mut desk, ToolsAct::Wide(false));

    open(&mut desk, FileLink::whole("target/debug/relay"), false);
    assert_eq!(pane(&desk).open[0].shows, FileShows::Nothing);
    write("files.not-text", &desk);

    open(
        &mut desk,
        FileLink::whole("crates/relay/src/greeting.rs"),
        false,
    );
    let gone = FileShows::Not(FilesProblem::Gone);
    assert_eq!(pane(&desk).open[0].shows, gone);
    write("files.gone", &desk);

    // Go to File with the tool window put away: what the agent changed, then
    // what was opened lately.
    open(
        &mut desk,
        FileLink::whole("crates/relay/src/session.rs"),
        false,
    );
    open(&mut desk, FileLink::whole("docs/IOS.md"), false);
    go(&mut desk, ToolsAct::Toggle);
    go(&mut desk, ToolsAct::GoToFile);
    let found = &pane(&desk).finds[0].found;
    assert!(
        !found.files.is_empty() && !found.lately.is_empty(),
        "{found:?}"
    );
    write("files.quick-open-recent", &desk);
    search(&mut desk, &Finder::Over, "rel");
    assert!(!pane(&desk).finds[0].found.files.is_empty());
    write("files.quick-open", &desk);
    let close = pane(&desk).finds[0].close.clone();
    press(&mut desk, &close);

    // The studio's own files, from its page among the devices.
    desk.go(DeskIntent::OpenPage(Page::Devices));
    show_device(&mut desk);
    let of = of_device(&desk);
    let src = at(&desk, "src");
    desk.go(Act::Files(of.clone(), FilesAct::Toggle(src)));
    let home = drawn(&desk, &of);
    assert!(home.contains(&"  amux".to_owned()), "{home:?}");
    write("device.files", &desk);
    desk.go(DeskIntent::CloseFiles);

    // An agent in a folder that holds nothing yet.
    let website = desk.studio.agent_in("start-website", "~/src/website");
    turn_to(&mut desk, website);
    go(&mut desk, ToolsAct::Open(Shows::Files));
    assert_eq!(rows(&desk), ["Empty"]);
    write("files.empty", &desk);

    // An agent at home, among a folder it may not read, one with nothing in
    // it and one still being read.
    let tidy = desk.studio.agent_in("tidy-home", "~");
    turn_to(&mut desk, tidy);
    go(&mut desk, ToolsAct::Open(Shows::Files));
    let documents = desk.studio.home().join("Documents");
    shut(&documents, true);
    for folder in ["Documents", "Downloads"] {
        let path = at(&desk, folder);
        files(&mut desk, FilesAct::Toggle(path));
    }
    let held = desk.w.hold_reply(&desk.app, Kind::ListFolder, desk.studio);
    let pictures = FilesAct::Toggle(at(&desk, "Pictures"));
    desk.app.press_stale(Act::Files(of_agent(&desk), pictures));
    desk.w.until_held(&held);
    let home = rows(&desk);
    for said in ["  NotAllowed", "  Empty", "  Loading"] {
        assert!(home.contains(&said.to_owned()), "{home:?}");
    }
    write("files.refused", &desk);
    shut(&documents, false);
    desk.w.release(held);
    desk.w.settle();

    // The studio cut off from here before anything of it was read.
    let mut desk = relay();
    let (studio, here) = (desk.studio, desk.here);
    desk.w.cut(studio, here);
    desk.w.settle();
    go(&mut desk, ToolsAct::Open(Shows::Files));
    assert_eq!(rows(&desk), ["Offline"]);
    write("files.offline", &desk);
    desk.go(DeskIntent::OpenPage(Page::Devices));
    show_device(&mut desk);
    assert_eq!(drawn(&desk, &of_device(&desk)), ["Offline"]);
    write("device.files-offline", &desk);
}

/// The relay's repository on the studio, with an agent that has fixed its
/// flaky test, seen from a laptop with the agent's chat open.
fn relay() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let here = w.machine("Ada's MacBook Pro");
    w.pair(studio, here);
    for (path, text) in REPOSITORY {
        studio.write(&format!("src/amux/{path}"), text);
    }
    studio.write("src/amux/crates/relay/src/link.rs", LINK_BEFORE);
    studio.write("src/amux/crates/relay/src/greeting.rs", GREETING);
    let reconnect = "src/amux/crates/relay/tests/reconnect.rs";
    studio.write(reconnect, RECONNECT_BEFORE);
    let relay_doc = RELAY_DOC.replace("from 20 ms", "from 50 ms");
    studio.write("src/amux/docs/RELAY.md", &relay_doc);
    studio.repo("src/amux");
    home(studio);
    let agent = studio.agent_in("fix-relay-flake", "~/src/amux");
    let mut desk = Desk::with(w, studio, here, agent);
    desk.go(DeskIntent::OpenChat(desk.chat.clone()));
    desk.say("The relay test fails about one run in twenty on CI. Can you find out why?");

    // What the agent changed, said as its turn ends.
    let amux = desk.studio.home().join("src/amux");
    let binary: Vec<u8> = (0..65_536u32).map(|at| (at % 7 * 37) as u8).collect();
    fs::create_dir_all(amux.join("target/debug")).expect("the folder is made");
    fs::write(amux.join("target/debug/relay"), binary).expect("it is written");
    fs::remove_file(amux.join("crates/relay/src/greeting.rs")).expect("it was there");
    desk.studio
        .write("src/amux/crates/relay/src/link.rs", LINK_AFTER);
    desk.studio
        .write("src/amux/crates/relay/src/hello.rs", HELLO);
    desk.studio.write(reconnect, RECONNECT_AFTER);
    desk.studio.write("src/amux/docs/RELAY.md", RELAY_DOC);
    desk.studio.agent_says(&desk.agent, ANSWER);
    desk.w.settle();
    desk
}

/// The rest of the studio's home, an empty folder or two among it.
fn home(studio: Machine) {
    studio.write(
        "Desktop/notes/today.md",
        "- ship 0.9.0\n- answer the relay review\n",
    );
    studio.write(
        "Documents/Taxes/2026/receipts.csv",
        "date,amount\n2026-03-02,48.20\n",
    );
    studio.write("Pictures/Screenshots/relay-hello.txt", "");
    studio.write("src/dotfiles/zshrc", "export EDITOR=hx\n");
    studio.write("todo.txt", "Look at the flaky relay test\n");
    for empty in ["Downloads", "src/website"] {
        fs::create_dir_all(studio.home().join(empty)).expect("the folder is made");
    }
}

/// A folder its own account may not read, or may again. Only the Mac's
/// storybook draws these screens, so it is shut as Unix does.
#[cfg(unix)]
fn shut(folder: &Path, shut: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if shut { 0o000 } else { 0o755 };
    fs::set_permissions(folder, fs::Permissions::from_mode(mode)).expect("its mode is set");
}

#[cfg(not(unix))]
fn shut(_: &Path, _: bool) {}

/// The chat of another agent of the studio's, open in place of the first.
fn turn_to(desk: &mut Desk, agent: AgentKey) {
    desk.w.settle();
    desk.agent = agent;
    desk.chat = desk.here.chat(&desk.agent);
    desk.go(DeskIntent::OpenChat(desk.chat.clone()));
}

fn tools(desk: &Desk, act: ToolsAct) -> DeskIntent {
    DeskIntent::Tools(desk.chat.clone(), act)
}

fn go(desk: &mut Desk, act: ToolsAct) {
    let intent = tools(desk, act);
    desk.go(intent);
}

fn press(desk: &mut Desk, offer: &Offer) {
    desk.app.press(offer);
    desk.w.settle();
}

fn of_agent(desk: &Desk) -> FilesOf {
    FilesOf::Agent(desk.chat.clone())
}

fn of_device(desk: &Desk) -> FilesOf {
    FilesOf::Device {
        profile: ByteKey(desk.here.profile()),
        host: ByteKey(desk.studio.host_id()),
    }
}

fn show_device(desk: &mut Desk) {
    desk.go(DeskIntent::OpenPage(Page::Devices));
    let studio = ByteKey(desk.studio.host_id());
    let files = desk
        .app
        .screen()
        .pages
        .devices
        .as_ref()
        .and_then(|page| page.rows.iter().find(|row| row.host == studio))
        .map(|row| row.files.clone())
        .expect("the studio is listed");
    press(desk, &files);
    let frame = &desk.app.screen().frame;
    assert_eq!(frame.rail, Rail::Devices);
    assert!(
        frame.device.is_some(),
        "its files are over the Devices part"
    );
}

fn files(desk: &mut Desk, act: FilesAct) {
    let of = of_agent(desk);
    desk.go(Act::Files(of, act));
}

fn pane(desk: &Desk) -> &FilesPane {
    let files = desk.app.screen().files.get(&of_agent(desk));
    files.expect("the agent's files are on screen")
}

fn open(desk: &mut Desk, link: FileLink, aside: bool) {
    files(desk, FilesAct::Open { link, aside });
}

/// Writes over what a search holds, and waits as long as the lines in files
/// take.
fn search(desk: &mut Desk, finder: &Finder, words: &str) {
    let field = FieldId::FindFiles(of_agent(desk), finder.clone());
    desk.app.write_over(&field, words);
    desk.w.settle();
    desk.w.advance(250);
}

fn lines(path: &str, first: u32, last: u32) -> FileLink {
    FileLink {
        line: Some(first),
        last_line: Some(last),
        ..FileLink::whole(path)
    }
}

/// Where a path under the studio's home is, as its device says it.
fn at(desk: &Desk, path: &str) -> String {
    let home = fs::canonicalize(desk.studio.home()).expect("the studio has a home");
    home.join(path).to_str().expect("it is text").to_owned()
}

fn front(desk: &Desk) -> Shows {
    let tools = desk.app.screen().frame.tools.as_ref();
    let tabs = &tools.expect("the tool window is there").tabs;
    let tab = tabs
        .iter()
        .find(|tab| tab.front)
        .expect("a tab is in front");
    tab.shows.clone()
}

fn tab_of(desk: &Desk, shows: &Shows) -> u64 {
    let tools = desk.app.screen().frame.tools.as_ref();
    let tabs = &tools.expect("the tool window is there").tabs;
    let tab = tabs
        .iter()
        .find(|tab| tab.shows == *shows)
        .expect("it has a tab");
    tab.id
}

fn rows(desk: &Desk) -> Vec<String> {
    drawn(desk, &of_agent(desk))
}

/// The rows of the tree as they read: deeper ones further in, a file's
/// changes counted, and a note in a folder's place by its kind.
fn drawn(desk: &Desk, of: &FilesOf) -> Vec<String> {
    let files = desk.app.screen().files.get(of);
    let rows = &files.expect("the files are on screen").rows;
    let rows = rows.get(&Listing::Tree).map_or(&[][..], |rows| &rows[..]);
    let rows = rows.iter().map(|row| {
        let name = match &row.of {
            FolderRowOf::Problem { problem } => format!("{problem:?}"),
            FolderRowOf::Loading => "Loading".to_owned(),
            FolderRowOf::Empty => "Empty".to_owned(),
            _ => row.name.clone(),
        };
        let changed = row.changed;
        let changed = changed.map(|it| format!(" +{} -{}", it.added, it.removed));
        let deep = "  ".repeat(row.depth as usize);
        format!("{deep}{name}{}", changed.unwrap_or_default())
    });
    rows.collect()
}

const ANSWER: &str = "Found it. The test cuts the link **before the relay has \
acknowledged the hello**, so on a slow runner the reconnect races the first \
handshake.

- `reconnect_after_cut` sleeps 50 ms instead of waiting for the link to settle
- on CI the hello takes up to 80 ms

The fix is to wait on the settled event:

```rust
link.settled().await;
relay.cut(&link);
```
";

/// The repository's files the agent leaves as they were.
const REPOSITORY: &[(&str, &str)] = &[
    (".gitignore", "target/\n"),
    (
        ".github/workflows/ci.yml",
        "name: CI\non: [push, pull_request]\njobs:\n  test:\n    runs-on: macos-15\n    \
         steps:\n      - uses: actions/checkout@v4\n      - run: just premerge\n",
    ),
    (
        "AGENTS.md",
        "# Operating Rules\n\nBuild, test and lint through `just`.\n",
    ),
    (
        "Cargo.lock",
        "# This file is automatically @generated by Cargo.\nversion = 4\n",
    ),
    (
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"3\"\n",
    ),
    (
        "README.md",
        "# amux\n\nA fleet of coding agents, on every device you have.\n",
    ),
    ("justfile", "premerge:\n    scripts/premerge\n"),
    (
        "apps/apple/Mac/Sources/AmuxMacApp.swift",
        "import SwiftUI\n\n@main\nstruct AmuxMacApp: App {\n    var body: some Scene {\n        \
         WindowGroup { Desk() }\n    }\n}\n",
    ),
    (
        "crates/relay/Cargo.toml",
        "[package]\nname = \"relay\"\nedition = \"2024\"\n",
    ),
    (
        "crates/relay/src/frame.rs",
        "//! What crosses a link, a frame at a time.\n\npub struct Frame {\n    pub bytes: \
         Vec<u8>,\n}\n",
    ),
    (
        "crates/relay/src/lib.rs",
        "//! The relay, which joins two devices that cannot reach each other.\n\nmod \
         frame;\nmod hello;\nmod link;\nmod session;\n\npub use link::Link;\n",
    ),
    (
        "crates/relay/src/session.rs",
        "//! One device's time on the relay, from its hello to its last frame.\n\npub struct \
         Session {\n    pub device: String,\n}\n",
    ),
    (
        "crates/relay/tests/a_link_cut_before_its_hello_was_answered_comes_back_with_every_frame_in_order.rs",
        "#[tokio::test]\nasync fn every_frame_comes_in_order() {}\n",
    ),
    (
        "crates/ui-view/src/lib.rs",
        "//! What every app draws, the same for each.\n",
    ),
    (
        "crates/wire/src/lib.rs",
        "//! What devices say to each other.\n",
    ),
    (
        "docs/IOS.md",
        "# The iPhone app\n\nThe phone draws what the core hands it, and nothing of its own.\n",
    ),
    (
        "docs/README.md",
        "# Docs\n\n- [The relay](RELAY.md)\n- [The iPhone app](IOS.md)\n",
    ),
];

const RELAY_DOC: &str = "# The relay

The relay joins two devices that cannot reach each other directly. Each \
dials it, says hello, and from then on it passes their frames along.

## A link

A link is one connection to the relay. It is **settled** once the relay has \
acknowledged its hello: until then, what is sent is held, and goes first once \
the answer comes.

| Event | What the link does |
| --- | --- |
| Dialled | Says hello and waits |
| Hello answered | Sends what it held |
| Cut | Dials again, waiting longer each time |

## Reconnecting

After a cut, a link dials again, from 20 ms up to five seconds between tries. \
A test that cuts a link should wait for it to settle first:

```rust
link.settled().await;
relay.cut(&link);
```

The link itself is in [link.rs](../crates/relay/src/link.rs).
";

const GREETING: &str = "//! The greeting a link sends first.

pub const GREETING: &[u8] = b\"amux-relay/1\";
";

const HELLO: &str = "//! The first words each end of a link says, and the wait for them.

use tokio::sync::watch;

/// Whether the far end has answered.
pub struct Hello {
    answered: watch::Receiver<bool>,
}

impl Hello {
    /// Resolves once the relay acknowledged the hello.
    pub async fn wait(&self) {
        let mut answered = self.answered.clone();
        let _ = answered.wait_for(|answered| *answered).await;
    }

    pub fn answered(&self) -> bool {
        *self.answered.borrow()
    }
}
";

const RECONNECT_BEFORE: &str = "use relay::testing::Relay;
use std::time::Duration;

#[tokio::test]
async fn reconnect_after_cut() {
    let relay = Relay::start().await;
    let link = relay.dial().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    relay.cut(&link);
    let again = link.reconnected().await.expect(\"it comes back\");
    assert!(again.is_open());
}
";

const RECONNECT_AFTER: &str = "use relay::testing::Relay;

#[tokio::test]
async fn reconnect_after_cut() {
    let relay = Relay::start().await;
    let link = relay.dial().await;
    link.settled().await;
    relay.cut(&link);
    let again = link.reconnected().await.expect(\"it comes back\");
    again.settled().await;
    assert!(again.is_open());
}
";

const LINK_BEFORE: &str = "//! One connection to the relay, and what keeps it whole.

use crate::frame::{Frame, Reader, Writer};
use std::time::Duration;

/// Longest wait between two tries at dialling again.
const PATIENCE: Duration = Duration::from_secs(5);

/// An open connection.
pub struct Link {
    address: Address,
    reader: Reader,
    writer: Writer,
}

impl Link {
    /// Dials the relay.
    pub async fn dial(address: Address) -> Result<Link, LinkError> {
        let socket = Socket::connect(&address)
            .await
            .map_err(|error| LinkError::Unreachable { address: address.clone(), error })?;
        let (reader, writer) = socket.split();
        Ok(Link {
            address,
            reader,
            writer,
        })
    }

    /// The link again, once it is back after a cut.
    pub async fn reconnected(&self) -> Result<Link, LinkError> {
        let mut wait = Duration::from_millis(50);
        loop {
            match self.dial_again().await {
                Ok(link) => return Ok(link),
                Err(error) if error.is_final() => return Err(error),
                Err(_) => tokio::time::sleep(wait).await,
            }
            wait = (wait * 2).min(PATIENCE);
        }
    }

    /// Sends a frame, after every one sent before it.
    pub async fn send(&mut self, frame: Frame) -> Result<(), LinkError> {
        self.writer.write(frame).await
    }

    async fn dial_again(&self) -> Result<Link, LinkError> {
        Link::dial(self.address.clone()).await
    }
}
";

const LINK_AFTER: &str = "//! One connection to the relay, and what keeps it whole.

use crate::frame::{Frame, Reader, Writer};
use crate::hello::Hello;
use std::time::Duration;

/// Longest wait between two tries at dialling again.
const PATIENCE: Duration = Duration::from_secs(5);

/// An open connection, whose far end may not have answered yet: what is sent before it has is kept, and goes first once it does.
pub struct Link {
    address: Address,
    reader: Reader,
    writer: Writer,
    hello: Hello,
}

impl Link {
    /// Dials the relay and says hello, without waiting for its answer.
    pub async fn dial(address: Address) -> Result<Link, LinkError> {
        let socket = Socket::connect(&address)
            .await
            .map_err(|error| LinkError::Unreachable { address: address.clone(), error })?;
        let (reader, mut writer) = socket.split();
        let hello = Hello::say(&mut writer).await?;
        Ok(Link {
            address,
            reader,
            writer,
            hello,
        })
    }

    /// Resolves once the relay acknowledged the hello.
    pub async fn settled(&self) {
        self.hello.wait().await
    }

    /// The link again, once it is back after a cut.
    pub async fn reconnected(&self) -> Result<Link, LinkError> {
        let mut wait = Duration::from_millis(20);
        loop {
            match self.dial_again().await {
                Ok(link) => {
                    link.settled().await;
                    return Ok(link);
                }
                Err(error) if error.is_final() => return Err(error),
                Err(_) => tokio::time::sleep(wait).await,
            }
            wait = (wait * 2).min(PATIENCE);
        }
    }

    /// Sends a frame, after every one sent before it.
    pub async fn send(&mut self, frame: Frame) -> Result<(), LinkError> {
        if !self.hello.answered() {
            self.writer.hold(frame);
            return Ok(());
        }
        for held in self.writer.release() {
            self.writer.write(held).await?;
        }
        self.writer.write(frame).await
    }

    async fn dial_again(&self) -> Result<Link, LinkError> {
        Link::dial(self.address.clone()).await
    }
}
";
