//! A message of the person's, on its own ground at the side they speak from.

use gui::el::{Align, El, by_hand_wide, column, maybe, words};
use gui::geom::rect;
use gui::text::span;
use ui_parts::message::{Message, message};

use crate::does::Do;
use crate::theme::*;

/// At the right, no wider than leaves its start in from the reader's edge.
/// `caption` stands under it: how it was sent, or what keeps it.
pub fn bubble(one: &Message<'_, Do>, caption: Option<String>, lit: u64) -> El<Do> {
    let held = message(&LOOK, one)
        .pad_xy(14.0, 10.0)
        .fill(WELL)
        .round(PANEL);
    let held = match lit {
        0 => held,
        lit => held.flashes(LIT, (&one.of.chat, lit)),
    };
    let held = by_hand_wide(
        [held],
        |room| (room.least(0), room.natural(0)),
        |room| {
            let widest = (room.width - READING_WIDTH / 5.0).max(80.0);
            let width = room.natural(0).min(widest);
            let height = room.height_at(0, width);
            room.put(0, rect(room.width - width, 0.0, width, height));
            height
        },
    );
    let caption = maybe(caption, |caption| {
        words(span(caption, CAPTION, TERTIARY))
            .side(Align::End)
            .aside()
    });
    column([held, caption]).gap(4.0).pads([6.0, 0.0, 14.0, 0.0])
}
