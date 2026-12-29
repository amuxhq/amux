//! The chat in the middle of the window: its rows down a width that is read
//! easily, the composer under them, and the way back to the newest row.

use app_core::feed::FeedAct;
use app_core::kit::ChatId;
use app_core::{Act, AwayReason, ChatPane, ChatProblem, Notice};
use app_desk::DeskScreen;
use gui::el::{Align, El, Offer, by_hand, column, layers, mark, maybe, nothing, row, words};
use gui::geom::rect;
use gui::list::BAR;
use gui::text::span;
use gui::window::ScrollBars;
use ui_parts::feed::{leads, preview_of};

use crate::asks::{ByKey, asks, keys_in_use};
use crate::composer::composer;
use crate::controls::cross_button;
use crate::does::Do;
use crate::feed::feed;
use crate::new_agent::new_agent;
use crate::ruler::{PITCH, ruler};
use crate::sandboxes::notice_card;
use crate::theme::*;
use crate::words::{chat as says, dated, here, offer};
use crate::{FromApp, icons, middle, open_chat};

/// The card beside a chat, where there is room for it.
const CARD_WIDTH: f32 = 296.0;
const CARD_INSET: f32 = 20.0;
const CARD_GAP: f32 = 24.0;
/// A chat no wider than this has no room for its card.
const COLUMN_LEAST: f32 = 560.0;
/// The room under what stands under the rows.
pub const FOOT: f32 = 18.0;
/// What is left of it, and over it, where the window is too short for what is
/// asked.
const FOOT_LEAST: f32 = 6.0;

/// Where a chat's column stands in this much room: how far in, how wide, and
/// whether its card is beside it.
pub fn column_in(room: f32, card: bool) -> (f32, f32, bool) {
    let taken = CARD_WIDTH + CARD_INSET + CARD_GAP;
    let beside = READING_WIDTH.min(room - GUTTER - taken);
    if card && beside >= COLUMN_LEAST {
        let x = ((room - beside) / 2.0).min(room - taken - beside);
        return (x.floor(), beside, true);
    }
    let width = READING_WIDTH.min(room - 2.0 * GUTTER).max(1.0);
    (((room - width) / 2.0).floor(), width, false)
}

pub fn chat(desk: &DeskScreen, app: &FromApp) -> El<Do> {
    let (now, drawn, around) = (app.now, app.drawn, app.around);
    let pictures = &drawn.pictures;
    let (now_ms, mac) = (now.ms(), around.command);
    // The rows make way for a bar that always shows, and all else goes with
    // them.
    let bar = match around.scroll_bars {
        ScrollBars::Always => BAR,
        ScrollBars::Overlay => 0.0,
    };
    let Some((id, chat)) = open_chat(desk) else {
        return new_agent(desk, pictures, now, mac);
    };
    let beside = chat.card.as_ref().filter(|card| card.worth_showing);
    let card = beside.is_some();
    let keys = desk.pages.keys.as_ref();
    // The message stays under what the agent asks: whoever was writing it
    // goes on, and sees that it is kept.
    let asked = maybe(chat.asks.as_ref(), |view| {
        let leads = leads(id, &preview_of(chat));
        let by = ByKey {
            wanted: keys,
            writes: chat.composer.has_message(),
            answers: true,
            mac,
        };
        asks(id, view, &chat.composer.stop, by, &leads, &drawn.patches).grow_down()
    });
    let writes = composer(id, chat, keys, pictures, desk.frame.picker.as_ref(), mac);
    let sandbox = maybe(chat.sandbox.as_ref(), |it| notice_card(&dated(it, now)));
    let used = maybe(chat.keys_in_use.as_ref(), keys_in_use);
    let foot = column([notices(chat, mac), sandbox, asked, used, writes]).gap(8.0);
    let fade = column([]).fade_down(CONTENT, CONTENT.alpha(0, 0)).unfelt();
    let kids = [
        feed(id, chat, card, now_ms, drawn).id("feed"),
        fade,
        to_newest(id, chat).id("to newest"),
        foot,
        column([ruler(id, &chat.ruler, now)]).id("ruler"),
        column([maybe(beside, |view| {
            crate::card::card(id, view, chat, app.opens, now_ms)
        })])
        .id("card"),
    ];
    by_hand(kids, move |room| {
        let Some(height) = room.height else {
            return 0.0;
        };
        let across = room.width - bar;
        let (x, width, card) = column_in(across, card);
        // Something asked at length has nearly all the height, and scrolls in
        // it, so that its answers are in sight.
        let foot = room.height_at(3, width).min(height - 2.0 * FOOT_LEAST);
        let under = (height - FOOT_LEAST - foot).min(FOOT);
        let rows = height - under - foot;
        room.put(0, rect(0.0, 0.0, room.width, rows));
        room.put(1, rect(0.0, 0.0, across, rows.min(16.0)));
        let wide = room.natural(2);
        let tall = room.height_at(2, wide);
        let middle = (x + (width - wide) / 2.0).round();
        room.put(2, rect(middle, (rows - 10.0 - tall).max(0.0), wide, tall));
        room.put(3, rect(x, rows, width, foot));
        let marks = room.height_at(4, GUTTER);
        let marks = marks.min(((rows - 16.0) / PITCH).floor() * PITCH);
        let marks = if marks < 3.0 * PITCH { 0.0 } else { marks };
        let top = ((rows - marks) / 2.0).round();
        room.put(4, rect(0.0, top, GUTTER, marks));
        if card {
            let tall = room.height_at(5, CARD_WIDTH);
            let tall = tall.min(height - 2.0 * CARD_INSET);
            let x = across - CARD_INSET - CARD_WIDTH;
            room.put(5, rect(x, CARD_INSET, CARD_WIDTH, tall));
        }
        height
    })
    .grow()
}

/// The way back to the newest row, for a reader in the chat's history. One who
/// opened something in a chat that all shows is not carried on by what comes
/// either, but has nowhere to go back to.
fn to_newest(id: &ChatId, chat: &ChatPane) -> El<Do> {
    let view = &chat.feed;
    let shown = !view.following && !chat.rows.is_empty();
    let does = Act::Feed(id.clone(), FeedAct::ToNewest);
    let icon = |side| mark(icons::ARROW_DOWN, side, SECONDARY);
    let what = match (shown, view.new_activity) {
        (false, _) => return column([]),
        (true, false) => middle(icon(14.0)).size(28.0, 28.0).name("Go to newest"),
        (true, true) => row([
            icon(12.0),
            words(span("New activity", SMALL.weight(MEDIUM), TEXT)).lines(1),
        ])
        .gap(5.0)
        .height(28.0)
        .pad_xy(12.0, 0.0),
    };
    layers([what
        .fill(RAISED)
        .held(WELL)
        .border(1.0, LINE)
        .round(14.0)
        .shadow(LYING)
        .help("Go to newest")
        .press(Offer::Ready(does.into()))])
    .over_more()
}

/// Why the chat is not current, why the reader was not taken to a message,
/// and what could not be opened.
fn notices(chat: &ChatPane, mac: bool) -> El<Do> {
    let view = &chat.feed;
    let quiet = |said: String| words(span(said, SMALL, SECONDARY));
    let gone = chat.gone.map(|gone| says::gone(gone).to_owned());
    let resumes = chat.composer.mode == ui_state::Composer::Resume;
    let problem = view.problem.as_ref();
    let away = problem.filter(|_| gone.is_none()).and_then(|it| {
        let why = match it {
            ChatProblem::HostAway { away, .. } | ChatProblem::ExitedAway { away, .. } => *away,
            ChatProblem::Detached { .. } => AwayReason::Offline,
            _ => return None,
        };
        Some(notice_card(&Notice {
            title: says::problem(it, resumes, here(mac))?,
            waits: why == AwayReason::Offline,
            ..Notice::default()
        }))
    });
    let problem = problem.filter(|_| away.is_none());
    let problem = gone.or_else(|| problem.and_then(|it| says::problem(it, resumes, here(mac))));
    let not_read = view.not_read.as_ref().map(says::not_read);
    let opening = view.opening.as_ref();
    let failed = opening.and_then(|it| Some((it, it.failed.as_ref()?)));
    let failed = maybe(failed, |(opening, why)| {
        let said = format!("It couldn’t be opened: {why}");
        let again = words(span("Try Again", SMALL.weight(MEDIUM), TEXT)).stiff();
        row([
            words(span(said, SMALL, FAILURE)),
            again.press(offer(&opening.again)),
            cross_button("Dismiss", offer(&opening.put_away)).size(20.0, 20.0),
        ])
        .gap(8.0)
        .side(Align::Start)
    });
    if away.is_none() && problem.is_none() && not_read.is_none() && failed.is_nothing() {
        return nothing();
    }
    let said = column([maybe(problem, quiet), maybe(not_read, quiet), failed]).gap(4.0);
    column([maybe(away, |card| card), said]).gap(8.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_makes_room_for_its_card_and_is_read_alone_where_there_is_none() {
        assert_eq!(column_in(1600.0, true), (432.0, 736.0, true));
        assert_eq!(column_in(1160.0, true), (84.0, 736.0, true));
        assert_eq!(column_in(960.0, true), (32.0, 588.0, true));
        assert_eq!(column_in(900.0, true), (82.0, 736.0, false));
        assert_eq!(column_in(500.0, false), (32.0, 436.0, false));
    }
}
