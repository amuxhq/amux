//! What crosses to the native side: only what it does not hold yet.

use app_core::feed::FeedAct;
use app_core::kit::Tally;
use app_core::{Act, RowKind};
use app_desk::DeskCore;
use serde_json::json;
use ui_format::{AttachmentView, ProsePart};
use wire::BlobRef;

use crate::support::{Desk, at_the_desk, far_away, while_it_works};

#[test]
fn fifty_words_added_to_one_row_cross_as_that_row_once_at_the_next_take() {
    let mut desk = while_it_works();
    // Words of one message, as the agent's provider streams them.
    let words = |n: u32| json!({ "type": "text", "id": "words", "delta": format!("word{n} ") });
    desk.studio.says(&desk.agent, words(0));
    desk.app.hold_takes();
    desk.app.take();
    for n in 1..=50 {
        desk.studio.says(&desk.agent, words(n));
    }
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
    // The row has its room before they come.
    assert_eq!((picture.width, picture.height), (1280, 800));
    desk.app.hold_takes();
    desk.app.press_stale(Act::Feed(
        desk.chat.clone(),
        FeedAct::Fetch(wire::ByteKey(picture.hash.clone())),
    ));
    desk.app.take();
    desk.w.settle();
    let taken = desk.app.take();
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
    desk.pick_as("shot.png", "image/png", 24, None);
    desk.file_is(Ok(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x05\0\0\0\x03\x20"));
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
