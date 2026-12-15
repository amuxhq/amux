//! What crosses to the native side: only what it does not hold yet.

use app_core::Act;
use app_core::feed::FeedAct;
use app_core::kit::Tally;
use app_desk::DeskCore;
use app_test::TestApp;
use app_world::Step;
use ui_view::{AttachmentView, ProsePart, RowKind};
use wire::BlobRef;

use crate::support::{Desk, at_the_desk, far_away};

#[test]
fn fifty_words_added_to_one_row_cross_as_that_row_once_at_the_next_take() {
    let mut desk = at_the_desk();
    let chunks = (0..51).map(|n| format!("word{n} ")).collect();
    desk.studio
        .agent_does(&desk.agent, &[Step::Text { chunks }]);
    // Taken once the row has its first word, the rest still to come.
    let app = desk.app.handle();
    let chat = desk.chat.clone();
    let rows = |app: &TestApp<DeskCore>| app.screen().chats[&chat].rows.len();
    let before = rows(&app);
    desk.w.until(|_| rows(&app) > before);
    desk.app.hold_takes();
    desk.app.take();
    desk.w.settle();
    let taken = desk.app.take();
    // The chat's row, and the sidebar's row of its agent, which shows the
    // last thing it said: each once, however many words came.
    let lists = (taken.changes, taken.row_bodies, taken.rows_placed);
    assert_eq!(lists, (2, 2, 0), "{taken:?}");
    assert!(desk.read().iter().any(|row| row.contains("word50")));
}

#[test]
fn a_pictures_bytes_arriving_redraw_it_and_move_no_row() {
    let mut desk = a_picture_sent_from_elsewhere();
    let picture = desk.picture();
    desk.app.hold_takes();
    desk.app.press_stale(Act::Feed(
        desk.chat.clone(),
        FeedAct::Fetch(wire::ByteKey(picture.hash.clone())),
    ));
    desk.app.take();
    let dump = |app: TestApp<DeskCore>| -> Vec<String> {
        app.screen().chats[&desk.chat]
            .rows
            .iter()
            .map(|r| format!("{:?}", **r))
            .collect()
    };
    let was = dump(desk.app.handle());
    let ag = |app: TestApp<DeskCore>| format!("{:?}", app.screen().agents);
    let wasa = ag(desk.app.handle());
    desk.w.settle();
    let taken = desk.app.take();
    let now = dump(desk.app.handle());
    eprintln!("AGW {wasa}\nAGN {}", ag(desk.app.handle()));
    for (a, b) in was.iter().zip(&now) {
        if a != b {
            eprintln!("WAS {a}\nNOW {b}");
        }
    }
    let lists = (taken.row_bodies, taken.rows_placed);
    assert_eq!((taken.resources, lists), (1, (0, 0)), "{taken:?}");
    assert!(desk.app.beside(|core| core.blob(&picture.hash)).is_some());
}

#[test]
fn nothing_crosses_while_nothing_happens() {
    let mut desk = at_the_desk();
    desk.agent_says("done");
    // What was finished before their eyes counts as seen after a moment.
    desk.w.advance(10 * 60 * 1000);
    desk.app.handed();
    desk.w.advance(10 * 60 * 1000);
    assert_eq!(desk.app.handed(), Tally::default());
}

/// At a device whose chat holds a picture sent from another, which this
/// one has not fetched.
fn a_picture_sent_from_elsewhere() -> Desk {
    let mut desk = far_away();
    desk.pick_as("shot.png", "image/png", 13, None);
    desk.file_is(Ok(b"\x89PNG\r\n\x1a\nimage"));
    desk.say("look at this");
    desk.app = desk.w.attach::<DeskCore>(desk.studio);
    let chat = desk.studio.chat(&desk.agent);
    desk.open(&chat);
    desk.chat = chat;
    desk
}

impl Desk {
    fn picture(&self) -> BlobRef {
        let rows = self.pane().rows.iter();
        let mut parts = rows.flat_map(|row| match &row.kind {
            RowKind::Prompt { text, .. } => &text[..],
            _ => &[],
        });
        let picture = parts.find_map(|part| match part {
            ProsePart::Attachment(AttachmentView::Image(picture)) => Some(picture.clone()),
            _ => None,
        });
        picture.expect("a message holds a picture")
    }
}
