//! The Review page over a chat: first look with comments, since-last review,
//! stale drafts, empty review, and opening a sent round.

use app_core::review::{ReviewAct, ReviewPageView, ReviewShown};
use app_core::{Act, FieldId, ReviewBanner, ReviewRowOf, ReviewView, RowKind, Tool};
use app_phone::{PhoneIntent, PhonePage};
use app_world::{Machine, Step, World};
use ui_format::{AttachmentView, LineKind, ProsePart};

use crate::pocket::{ChatPocket, PHONE, PICTURE, Scene, Screens, said};

pub const SCENES: &[Scene] = &[
    page,
    map,
    since_last,
    drafts_stale,
    drafts_kept,
    empty,
    round,
];

const TEST: &str = "crates/relay/tests/reconnect.rs";
const LINK: &str = "crates/relay/src/link.rs";
const HELLO: &str = "crates/relay/src/hello.rs";
const WORDS: &str = "apps/apple/Packages/AmuxCore/Sources/AmuxWords/LinkWords.swift";

const SETTLED: &str = "+    link.settled().await;";
const DIAL: &str = "     let link = relay.dial(&host).await?;";
const TIMEOUT_ASKED: &str =
    "Is there a timeout on settled()? A link that never settles would hang the test.";
const NAME_THE_HOST: &str = "Name the host in the dial, so a failure says which one it was.";

fn page(screens: &Screens) {
    let mut cp = relay_fix();
    open(&mut cp);
    for path in [WORDS, HELLO, LINK] {
        mark_read(&mut cp, path);
    }
    comment(&mut cp, SETTLED, TIMEOUT_ASKED);
    begin(
        &mut cp,
        "     let back = link.reconnected().await?;",
        "Assert the reconnect lands within the backoff’s first step, too.",
    );
    assert_eq!(notes(&cp), [TIMEOUT_ASKED]);
    assert!(review_page(&cp).writing.is_some());
    cp.write(screens, "review.page");
}

fn map(screens: &Screens) {
    let mut cp = relay_fix();
    open(&mut cp);
    mark_read(&mut cp, WORDS);
    comment(&mut cp, SETTLED, TIMEOUT_ASKED);
    let review = |cp: &ChatPocket, act| Act::Review(cp.chat.clone(), act);
    cp.go(review(&cp, ReviewAct::Map(true)));
    assert!(review_page(&cp).map);
    cp.write(screens, "review.map");

    let field = FieldId::ReviewSearch(cp.chat.clone());
    cp.p.app.type_into(&field, "link");
    let found = review_page(&cp).found.clone();
    assert!(!found.files.is_empty() && !found.lines.is_empty());
    cp.write(screens, "review.found");

    let line = found.lines[0].clone();
    let to = ReviewAct::GoTo {
        path: line.path,
        row: Some(line.target.clone()),
    };
    cp.go(review(&cp, to));
    let page = review_page(&cp);
    assert!(!page.map, "it is put away");
    assert_eq!(page.jump.as_ref().map(|it| &it.row), Some(&line.target));
}

fn since_last(screens: &Screens) {
    let mut cp = relay_fix();
    open(&mut cp);
    first_round(&mut cp);
    cp.p.back();
    open(&mut cp);
    comment(
        &mut cp,
        "+    timeout(SETTLE, link.settled()).await??;",
        "Good. Say in a comment what SETTLE is sized for.",
    );
    let header = review_page(&cp)
        .header
        .clone()
        .expect("the page has a head");
    assert_eq!(header.view, ReviewView::SinceLast);
    assert_eq!(header.views.len(), 2);
    let notes = notes(&cp);
    assert!(notes.iter().any(|note| note == TIMEOUT_ASKED), "{notes:?}");
    assert!(notes.iter().any(|note| note == NAME_THE_HOST), "{notes:?}");
    cp.write(screens, "review.since-last");
}

fn drafts_stale(screens: &Screens) {
    let mut cp = relay_fix();
    open(&mut cp);
    comment(&mut cp, SETTLED, TIMEOUT_ASKED);
    agent_writes(&mut cp, TEST, TEST_AFTER_ROUND);
    let banners = &review_page(&cp).banners;
    assert_eq!(banners, &[ReviewBanner::ChangedSinceYouStarted]);
    assert!(review_page(&cp).refresh.ready().is_some());
    cp.write(screens, "review.drafts-stale");
}

/// Comments left for later, while the agent works.
fn drafts_kept(screens: &Screens) {
    let mut cp = relay_fix();
    cp.say("Look for the same race in the phone’s link.");
    open(&mut cp);
    comment(&mut cp, SETTLED, TIMEOUT_ASKED);
    cp.p.back();
    cp.write(screens, "composer.review");
}

fn empty(screens: &Screens) {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let phone = w.phone(PHONE);
    w.pair(phone, studio);
    write_before(studio);
    studio.repo("amux");
    studio.git("amux", &["checkout", "--quiet", "-b", "relay-flake"]);
    let agent = studio.agent_in("relay-flake", "~/amux");
    let mut cp = ChatPocket::with(w, studio, phone, agent);
    cp.go(PhoneIntent::Open(PhonePage::Chat(cp.chat.clone())));
    open(&mut cp);
    assert!(review_page(&cp).empty.is_some());
    cp.write(screens, "review.empty");
}

fn round(screens: &Screens) {
    let mut cp = relay_fix();
    open(&mut cp);
    first_round(&mut cp);
    cp.p.back();
    let rows = cp.p.app.screen().chats[&cp.chat].rows.clone();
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
    let chat = cp.chat.clone();
    cp.go(Act::Review(chat, ReviewAct::OpenRound { sent, text }));
    let round = shown(&cp).round.clone().expect("the round is up");
    assert_eq!((round.number, round.text), (1, None));
    cp.write(screens, "review.round");
}

fn first_round(cp: &mut ChatPocket) {
    comment(cp, DIAL, NAME_THE_HOST);
    comment(cp, SETTLED, TIMEOUT_ASKED);
    cp.say("Two things on the test before this goes in.");
    agent_writes(cp, TEST, TEST_AFTER_ROUND);
}

fn relay_fix() -> ChatPocket {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let phone = w.phone(PHONE);
    w.pair(phone, studio);
    write_before(studio);
    studio.repo("amux");
    studio.git("amux", &["checkout", "--quiet", "-b", "relay-flake"]);
    write_after(studio);
    let agent = studio.agent_in("relay-flake", "~/amux");
    let mut cp = ChatPocket::with(w, studio, phone, agent);
    cp.go(PhoneIntent::Open(PhonePage::Chat(cp.chat.clone())));
    cp.say("The reconnect test fails on CI about one run in twenty. Find out why and fix it.");
    cp.agent_does(&[
        said(
            "The test cut the link before the relay had answered its hello, so on a slow \
             runner the reconnect raced the first handshake. A link now says when it is \
             settled, and the test waits for that before it cuts.",
        ),
        Step::TurnEnd,
    ]);
    cp
}

fn open(cp: &mut ChatPocket) {
    let chat = cp.chat.clone();
    cp.go(PhoneIntent::Open(PhonePage::Tool(chat, Tool::Review)));
}

fn shown(cp: &ChatPocket) -> &ReviewShown {
    cp.p.app.screen().chats[&cp.chat]
        .parts
        .review
        .as_ref()
        .expect("there is a review")
}

fn review_page(cp: &ChatPocket) -> &ReviewPageView {
    shown(cp).page.as_ref().expect("the page is on screen")
}

fn review(cp: &mut ChatPocket, act: ReviewAct) {
    let chat = cp.chat.clone();
    cp.go(Act::Review(chat, act));
}

fn mark_read(cp: &mut ChatPocket, path: &str) {
    review(
        cp,
        ReviewAct::Read {
            path: path.to_owned(),
            read: true,
        },
    );
}

fn row(cp: &ChatPocket, reads: &str) -> String {
    let pane = &cp.p.app.screen().chats[&cp.chat];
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

fn begin(cp: &mut ChatPocket, on: &str, words: &str) {
    let row = row(cp, on);
    review(cp, ReviewAct::CommentOn(row));
    let field = FieldId::ReviewComment(cp.chat.clone());
    cp.p.app.type_into(&field, words);
}

fn comment(cp: &mut ChatPocket, on: &str, words: &str) {
    begin(cp, on, words);
    let save = review_page(cp)
        .writing
        .as_ref()
        .expect("a comment is being written")
        .save
        .clone();
    cp.p.press(&save);
}

fn notes(cp: &ChatPocket) -> Vec<String> {
    let pane = &cp.p.app.screen().chats[&cp.chat];
    pane.review
        .iter()
        .filter_map(|row| match &row.of {
            ReviewRowOf::Comment(comment) => Some(comment.text.clone()),
            _ => None,
        })
        .collect()
}

fn agent_writes(cp: &mut ChatPocket, path: &str, contents: &str) {
    cp.studio.write(&format!("amux/{path}"), contents);
    cp.agent_does(&[
        said("Done: the test now gives the link five seconds to settle."),
        Step::TurnEnd,
    ]);
}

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
version = 4

[[package]]
name = "relay"
version = "0.10.18"
dependencies = [
 "bytes",
 "tokio",
]
"#;

const LOCK_AFTER: &str = r#"# This file is automatically @generated by Cargo.
version = 4

[[package]]
name = "relay"
version = "0.10.18"
dependencies = [
 "bytes",
 "tokio",
 "tokio-util",
]
"#;

const WORDS_BEFORE: &str = r#"import AmuxValues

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

pub fn greeting(host: &str) -> Frame {
    Frame::Hello {
        host: host.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}
"#;

const HELLO_NEW: &str = r#"//! The first words each end of a link says, and the wait for them.

use tokio::sync::watch;

pub struct Hello {
    answered: watch::Receiver<bool>,
}

impl Hello {
    pub async fn wait(&self) {
        let mut answered = self.answered.clone();
        let _ = answered.wait_for(|answered| *answered).await;
    }
}
"#;

const LINK_BEFORE: &str = r#"//! A link to the relay: one socket, framed, that comes back after a cut.

use crate::frame::{Frame, Reader, Writer};
use std::time::Duration;

pub struct Link {
    reader: Reader,
    writer: Writer,
}

impl Link {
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

pub struct Link {
    reader: Reader,
    writer: Writer,
    hello: Hello,
}

impl Link {
    pub async fn settled(&self) {
        self.hello.wait().await
    }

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
";

const RELAY_AFTER: &str = "\
# The relay

Two devices that cannot reach each other directly talk through the relay.
Each keeps one link to it open, and the relay forwards what one sends to
the other.

A link is open once its socket is, and nothing is sent on it before the
hello is answered: `Link::settled` resolves then.
";
