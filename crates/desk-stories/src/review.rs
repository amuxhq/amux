//! The Review tab of the tool window: what an agent changed, with the
//! comments written on it, in each state that changes how it is drawn.

use app_core::kit::Kind;
use app_core::review::{ReviewAct, ReviewPageView, ReviewShown};
use app_core::{Act, FieldId, ReviewBanner, ReviewRowOf, ReviewView, RowKind};
use app_desk::{DeskIntent, Shows, ToolsAct};
use app_world::{Machine, Step, World};
use ui_format::{AttachmentView, LineKind, ProsePart};

use crate::desk::{Desk, PICTURE, Screens};

pub fn write(screens: &Screens) {
    page(screens);
    picked(screens);
    since_last(screens);
    drafts_stale(screens);
    empty(screens);
    loading(screens);
    offline(screens);
    round(screens);
    files(screens);
    search(screens);
}

const TEST: &str = "crates/relay/tests/reconnect.rs";
const LINK: &str = "crates/relay/src/link.rs";
const HELLO: &str = "crates/relay/src/hello.rs";
const WORDS: &str = "apps/apple/Packages/AmuxCore/Sources/AmuxWords/LinkWords.swift";

/// The settled line of the test, and the comments it was given.
const SETTLED: &str = "+    link.settled().await;";
const DIAL: &str = "     let link = relay.dial(&host).await?;";
const TIMEOUT_ASKED: &str =
    "Is there a timeout on settled()? A link that never settles would hang the test.";
const NAME_THE_HOST: &str = "Name the host in the dial, so a failure says which one it was.";

/// A first look with some files read, a comment saved and another being
/// written.
fn page(screens: &Screens) {
    let mut desk = relay_fix(false);
    open(&mut desk);
    for path in [WORDS, HELLO, LINK] {
        mark_read(&mut desk, path);
    }
    comment(&mut desk, SETTLED, TIMEOUT_ASKED);
    begin(
        &mut desk,
        "     let back = link.reconnected().await?;",
        "Assert the reconnect lands within the backoff's first step, too.",
    );
    assert_eq!(notes(&desk), [TIMEOUT_ASKED]);
    assert!(review_page(&desk).writing.is_some());
    desk.write(screens, "review.page");
}

/// Two lines picked to comment on.
fn picked(screens: &Screens) {
    let mut desk = relay_fix(false);
    open(&mut desk);
    for path in [WORDS, HELLO, LINK] {
        mark_read(&mut desk, path);
    }
    let (first, last) = (row(&desk, DIAL), row(&desk, SETTLED));
    review(&mut desk, ReviewAct::Select(first));
    review(&mut desk, ReviewAct::Extend(last));
    assert!(review_page(&desk).picked.is_some());
    desk.write(screens, "review.picked");
}

/// The next look after a round: the comments sent then, one outdated by
/// what the agent did with it, and a draft on its new line.
fn since_last(screens: &Screens) {
    let mut desk = relay_fix(false);
    open(&mut desk);
    first_round(&mut desk);
    shut(&mut desk);
    open(&mut desk);
    comment(
        &mut desk,
        "+    timeout(SETTLE, link.settled()).await??;",
        "Good. Say in a comment what SETTLE is sized for.",
    );
    let header = review_page(&desk)
        .header
        .clone()
        .expect("the page has a head");
    assert_eq!(header.view, ReviewView::SinceLast);
    assert_eq!(header.views.len(), 2, "both views to switch between");
    let notes = notes(&desk);
    assert!(notes.iter().any(|note| note == TIMEOUT_ASKED), "{notes:?}");
    assert!(notes.iter().any(|note| note == NAME_THE_HOST), "{notes:?}");
    desk.write(screens, "review.since-last");
}

/// Drafts written, then the agent changed code under them.
fn drafts_stale(screens: &Screens) {
    let mut desk = relay_fix(false);
    open(&mut desk);
    comment(&mut desk, SETTLED, TIMEOUT_ASKED);
    agent_writes(&mut desk, TEST, TEST_AFTER_ROUND);
    let banners = &review_page(&desk).banners;
    assert_eq!(banners, &[ReviewBanner::ChangedSinceYouStarted]);
    assert!(review_page(&desk).refresh.ready().is_some());
    desk.write(screens, "review.drafts-stale");
}

/// An agent on a branch with nothing changed on it.
fn empty(screens: &Screens) {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    write_before(studio);
    studio.repo("amux");
    studio.git("amux", &["checkout", "--quiet", "-b", "relay-flake"]);
    let mut desk = open_agent(w, studio, studio);
    open(&mut desk);
    assert!(review_page(&desk).empty.is_some());
    desk.write(screens, "review.empty");
}

/// The review asked for, and no answer yet.
fn loading(screens: &Screens) {
    let mut desk = relay_fix(false);
    let agent = desk.agent.clone();
    let _held = desk.w.hold_reply(&desk.app, Kind::OpenReview, &agent);
    open(&mut desk);
    assert!(review_page(&desk).opening);
    desk.write(screens, "review.loading");
}

/// Read once, then looked at again with the agent's device out of reach.
fn offline(screens: &Screens) {
    let mut desk = relay_fix(true);
    open(&mut desk);
    for path in [WORDS, HELLO] {
        mark_read(&mut desk, path);
    }
    shut(&mut desk);
    let (studio, here) = (desk.studio, desk.here);
    desk.w.cut(studio, here);
    desk.w.advance(60_000);
    open(&mut desk);
    assert_eq!(review_page(&desk).banners, [ReviewBanner::Unreachable]);
    assert!(desk.app.screen().chats[&desk.chat].review.iter().count() > 0);
    desk.write(screens, "review.offline");
}

/// The round a message sent, opened from that message after the agent
/// went on changing code.
fn round(screens: &Screens) {
    let mut desk = relay_fix(false);
    open(&mut desk);
    first_round(&mut desk);
    shut(&mut desk);
    let rows = desk.app.screen().chats[&desk.chat].rows.clone();
    let sent = rows.iter().find_map(|row| match &row.kind {
        RowKind::Prompt { text, .. } => text.iter().find_map(|part| match part {
            ProsePart::Attachment(AttachmentView::SentReview { review, text, .. }) => {
                Some((review.clone(), text.clone()))
            }
            _ => None,
        }),
        _ => None,
    });
    let (sent, text) = sent.expect("the message holds the review it sent");
    desk.go(Act::Review(
        desk.chat.clone(),
        ReviewAct::OpenRound { sent, text },
    ));
    let round = shown(&desk).round.clone().expect("the round is up");
    assert_eq!((round.number, round.text), (1, None));
    desk.write(screens, "review.round");
}

/// The review with the window to itself, its list of files beside it, and
/// then beside the chat, too narrow for the list. Whether the list is shown
/// is the window's own.
fn files(screens: &Screens) {
    let mut desk = relay_fix(false);
    open(&mut desk);
    mark_read(&mut desk, LINK);
    desk.go(DeskIntent::Tools(desk.chat.clone(), ToolsAct::Wide(true)));
    let screen = desk.app.screen();
    assert!(screen.frame.tools.as_ref().is_some_and(|tools| tools.wide));
    assert!(screen.frame.sidebar.on, "the fleet is still listed");
    assert_eq!(screen.chats[&desk.chat].review_map.len(), 8);
    desk.write(screens, "review.files");
    desk.write(screens, "review.files-hidden");
    desk.go(DeskIntent::Tools(desk.chat.clone(), ToolsAct::Wide(false)));
    let tools = desk.app.screen().frame.tools.clone();
    assert!(tools.is_some_and(|tools| tools.open && !tools.wide));
    desk.write(screens, "review.files-floating");
}

/// The review's files searched for a word.
fn search(screens: &Screens) {
    let mut desk = relay_fix(false);
    open(&mut desk);
    mark_read(&mut desk, LINK);
    desk.go(DeskIntent::Tools(desk.chat.clone(), ToolsAct::Wide(true)));
    let field = FieldId::ReviewSearch(desk.chat.clone());
    desk.app.write_over(&field, "settled");
    desk.w.settle();
    let found = &review_page(&desk).found;
    assert!(!found.definitions.is_empty() && !found.lines.is_empty());
    desk.write(screens, "review.search");
}

/// Two comments on the test, sent with a message, and the agent's answer
/// to them: a timeout round the wait.
fn first_round(desk: &mut Desk) {
    comment(desk, DIAL, NAME_THE_HOST);
    comment(desk, SETTLED, TIMEOUT_ASKED);
    desk.say("Two things on the test before this goes in.");
    agent_writes(desk, TEST, TEST_AFTER_ROUND);
}

/// The agent fixing a flaky test, in `~/amux` on a branch of its own, with
/// its chat open on this device or, `far`, on another.
fn relay_fix(far: bool) -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let here = match far {
        true => {
            let laptop = w.machine("Ada's MacBook Pro");
            w.pair(studio, laptop);
            laptop
        }
        false => studio,
    };
    write_before(studio);
    studio.repo("amux");
    studio.git("amux", &["checkout", "--quiet", "-b", "relay-flake"]);
    write_after(studio);
    let mut desk = open_agent(w, studio, here);
    desk.say("The reconnect test fails on CI about one run in twenty. Find out why and fix it.");
    desk.agent_does(&[
        text(
            "The test cut the link before the relay had answered its hello, so on a slow \
             runner the reconnect raced the first handshake. A link now says when it is \
             settled, and the test waits for that before it cuts.",
        ),
        Step::TurnEnd,
    ]);
    desk
}

fn open_agent(w: World, studio: Machine, here: Machine) -> Desk {
    let agent = studio.agent_in("relay-flake", "~/amux");
    let mut desk = Desk::with(w, studio, here, agent);
    desk.go(DeskIntent::OpenChat(desk.chat.clone()));
    desk
}

/// Opens the Review tab of the chat's tool window.
fn open(desk: &mut Desk) {
    let chat = desk.chat.clone();
    desk.go(DeskIntent::Tools(chat, ToolsAct::Open(Shows::Review)));
    let tools = desk.app.screen().frame.tools.clone();
    let tabs = tools.expect("the chat is on screen").tabs;
    let front = tabs.iter().find(|tab| tab.front);
    assert_eq!(front.map(|tab| &tab.shows), Some(&Shows::Review));
}

/// Closes it.
fn shut(desk: &mut Desk) {
    let tools = desk.app.screen().frame.tools.clone();
    let tabs = tools.expect("the chat is on screen").tabs;
    let tab = tabs.iter().find(|tab| tab.shows == Shows::Review);
    let close = tab.expect("the review is open").close.clone();
    desk.app.press(&close);
    desk.w.settle();
}

fn shown(desk: &Desk) -> &ReviewShown {
    let pane = &desk.app.screen().chats[&desk.chat];
    pane.parts.review.as_ref().expect("there is a review")
}

fn review_page(desk: &Desk) -> &ReviewPageView {
    shown(desk).page.as_ref().expect("the page is on screen")
}

fn review(desk: &mut Desk, act: ReviewAct) {
    desk.go(Act::Review(desk.chat.clone(), act));
}

fn mark_read(desk: &mut Desk, path: &str) {
    let path = path.to_owned();
    review(desk, ReviewAct::Read { path, read: true });
}

/// The key of the only line that reads so, after its sign.
fn row(desk: &Desk, reads: &str) -> String {
    let pane = &desk.app.screen().chats[&desk.chat];
    let mut lines = pane.review.iter().filter(|row| match &row.of {
        ReviewRowOf::Line(line) => {
            let sign = match line.kind {
                LineKind::Added => '+',
                LineKind::Removed => '-',
                LineKind::Context => ' ',
            };
            format!("{sign}{}", line.text) == reads
        }
        _ => false,
    });
    let row = lines
        .next()
        .unwrap_or_else(|| panic!("{reads:?} is on the page"));
    assert!(lines.next().is_none(), "{reads:?} is there once");
    row.key.clone()
}

/// Begins a comment on the line that reads so, and types it.
fn begin(desk: &mut Desk, on: &str, words: &str) {
    let row = row(desk, on);
    review(desk, ReviewAct::CommentOn(row));
    let field = FieldId::ReviewComment(desk.chat.clone());
    desk.app.type_into(&field, words);
}

/// Writes a comment and saves it.
fn comment(desk: &mut Desk, on: &str, words: &str) {
    begin(desk, on, words);
    let writing = review_page(desk).writing.as_ref();
    let save = writing.expect("a comment is being written").save.clone();
    desk.app.press(&save);
    desk.w.settle();
}

/// The words of the comments on the page.
fn notes(desk: &Desk) -> Vec<String> {
    let pane = &desk.app.screen().chats[&desk.chat];
    let comments = pane.review.iter().filter_map(|row| match &row.of {
        ReviewRowOf::Comment(comment) => Some(comment.text.clone()),
        _ => None,
    });
    comments.collect()
}

/// The agent changes a file and ends its turn.
fn agent_writes(desk: &mut Desk, path: &str, contents: &str) {
    desk.studio.write(&format!("amux/{path}"), contents);
    desk.agent_does(&[
        text("Done: the test now gives the link five seconds to settle."),
        Step::TurnEnd,
    ]);
}

fn text(words: &str) -> Step {
    Step::Text {
        chunks: vec![words.to_owned()],
    }
}

/// The relay as it is on main.
fn write_before(studio: Machine) {
    let files = [
        ("Cargo.lock", LOCK_BEFORE),
        (WORDS, WORDS_BEFORE),
        ("crates/relay/src/greeting.rs", GREETING),
        (LINK, LINK_BEFORE),
        (TEST, TEST_BEFORE),
        ("docs/RELAY.md", RELAY_BEFORE),
    ];
    for (path, text) in files {
        studio.write(&format!("amux/{path}"), text);
    }
}

/// The agent's fix, not committed yet: eight files changed.
fn write_after(studio: Machine) {
    let files = [
        ("Cargo.lock", LOCK_AFTER),
        (WORDS, WORDS_AFTER),
        (HELLO, HELLO_NEW),
        (LINK, LINK_AFTER),
        (TEST, TEST_AFTER),
        ("docs/RELAY.md", RELAY_AFTER),
    ];
    for (path, text) in files {
        studio.write(&format!("amux/{path}"), text);
    }
    let amux = studio.home().join("amux");
    std::fs::remove_file(amux.join("crates/relay/src/greeting.rs")).expect("it is removed");
    let picture = amux.join("docs/assets/relay-hello.png");
    std::fs::create_dir_all(picture.parent().expect("it is in a folder")).expect("it is made");
    std::fs::write(picture, PICTURE).expect("the picture is written");
}

const LOCK_BEFORE: &str = r#"# This file is automatically @generated by Cargo.
# It is not intended for manual editing.
version = 4

[[package]]
name = "relay"
version = "0.10.18"
dependencies = [
 "bytes",
 "tokio",
]

[[package]]
name = "tokio"
version = "1.47.1"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "89e49afdadebb872d3145a5638b59eb0691ea23e46ca484037cfab3b76b95038"
dependencies = [
 "bytes",
 "pin-project-lite",
]
"#;

const LOCK_AFTER: &str = r#"# This file is automatically @generated by Cargo.
# It is not intended for manual editing.
version = 4

[[package]]
name = "relay"
version = "0.10.18"
dependencies = [
 "bytes",
 "tokio",
 "tokio-util",
]

[[package]]
name = "tokio"
version = "1.48.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "ff360e02eab121e0bc37a2d3b4d4dc622e6eda3a8e5253d5435ecf5bd4c68408"
dependencies = [
 "bytes",
 "pin-project-lite",
]

[[package]]
name = "tokio-util"
version = "0.7.16"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "14307c986784f72ef81c89db7d9e28d6ac26d16213b109ea501696195e6e3ce5"
dependencies = [
 "bytes",
 "tokio",
]
"#;

const WORDS_BEFORE: &str = r#"import AmuxValues

/// What a link's state reads as, wherever it is shown.
public enum LinkWords {
    public static func state(_ link: LinkState) -> String {
        switch link {
        case .open: "Connected"
        case .closed: "Offline"
        }
    }
}
"#;

const WORDS_AFTER: &str = r#"import AmuxValues

/// What a link's state reads as, wherever it is shown.
public enum LinkWords {
    public static func state(_ link: LinkState) -> String {
        switch link {
        case .settled: "Connected"
        case .open: "Connecting…"
        case .closed: "Offline"
        }
    }
}
"#;

const GREETING: &str = r#"//! The greeting a link sends once its socket is open.

use crate::frame::Frame;

/// The first frame on every link: who is calling, and what it speaks.
pub fn greeting(host: &str) -> Frame {
    Frame::Hello {
        host: host.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

/// Whether a frame is the greeting's answer.
pub fn is_answer(frame: &Frame) -> bool {
    matches!(frame, Frame::Welcome { .. })
}
"#;

const HELLO_NEW: &str = r#"//! The first words each end of a link says, and the wait for them.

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
}
"#;

const LINK_BEFORE: &str = r#"//! A link to the relay: one socket, framed, that comes back after a cut.

use crate::frame::{Frame, Reader, Writer};
use std::time::Duration;

/// A framed connection to the relay.
pub struct Link {
    reader: Reader,
    writer: Writer,
}

impl Link {
    /// Sends one frame.
    pub async fn send(&mut self, frame: Frame) -> Result<(), LinkError> {
        self.writer.write(frame).await
    }

    /// The next frame, once it comes.
    pub async fn next(&mut self) -> Result<Frame, LinkError> {
        self.reader.read().await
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
            wait = (wait * 2).min(Duration::from_secs(5));
        }
    }
}
"#;

const LINK_AFTER: &str = r#"//! A link to the relay: one socket, framed, that comes back after a cut.

use crate::frame::{Frame, Reader, Writer};
use crate::hello::Hello;
use std::time::Duration;

/// A framed connection to the relay.
pub struct Link {
    reader: Reader,
    writer: Writer,
    hello: Hello,
}

impl Link {
    /// Sends one frame.
    pub async fn send(&mut self, frame: Frame) -> Result<(), LinkError> {
        self.writer.write(frame).await
    }

    /// The next frame, once it comes.
    pub async fn next(&mut self) -> Result<Frame, LinkError> {
        self.reader.read().await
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
            wait = (wait * 2).min(Duration::from_secs(5));
        }
    }
}
"#;

const TEST_BEFORE: &str = r#"//! A link cut under load comes back, and says so.

use std::time::Duration;

use relay::testing::{Relay, host};

#[tokio::test]
async fn reconnect_after_cut() -> Result<()> {
    let host = host("studio");
    let relay = Relay::start().await;
    let link = relay.dial(&host).await?;
    // Give the hello time to land.
    tokio::time::sleep(Duration::from_millis(50)).await;
    relay.cut(&link);

    let back = link.reconnected().await?;
    assert!(back.is_open());
    Ok(())
}
"#;

const TEST_AFTER: &str = r#"//! A link cut under load comes back, and says so.

use std::time::Duration;

use relay::testing::{Relay, host};

#[tokio::test]
async fn reconnect_after_cut() -> Result<()> {
    let host = host("studio");
    let relay = Relay::start().await;
    let link = relay.dial(&host).await?;
    // Cut only once the relay has acknowledged the hello:
    // a slow runner otherwise races the first handshake.
    link.settled().await;
    relay.cut(&link);

    let back = link.reconnected().await?;
    assert!(back.is_open());
    Ok(())
}
"#;

const TEST_AFTER_ROUND: &str = r#"//! A link cut under load comes back, and says so.

use std::time::Duration;

use relay::testing::{Relay, host};
use tokio::time::timeout;

const SETTLE: Duration = Duration::from_secs(5);

#[tokio::test]
async fn reconnect_after_cut() -> Result<()> {
    let host = host("studio");
    let relay = Relay::start().await;
    let link = relay.dial(&host).await?;
    // Cut only once the relay has acknowledged the hello:
    // a slow runner otherwise races the first handshake.
    timeout(SETTLE, link.settled()).await??;
    relay.cut(&link);

    let back = link.reconnected().await?;
    assert!(back.is_open());
    Ok(())
}
"#;

const RELAY_BEFORE: &str = "\
# The relay

Two devices that cannot reach each other directly talk through the relay.
Each keeps one link to it open, and the relay forwards what one sends to
the other.

## A link's life

A link is open once its socket is, and nothing is sent on it before the
hello is written.

A cut link is dialled again, waiting longer after each failure, up to five
seconds.
";

const RELAY_AFTER: &str = "\
# The relay

Two devices that cannot reach each other directly talk through the relay.
Each keeps one link to it open, and the relay forwards what one sends to
the other.

## A link's life

A link is open once its socket is, and nothing is sent on it before the
hello is answered: `Link::settled` resolves then, and a test that cuts a link waits for it, so that a slow machine does not cut one that was never whole.

A cut link is dialled again, waiting longer after each failure, up to five
seconds.
";
