//! A chat's page: its rows down the whole of it, behind the system's bars,
//! and over their end what the agent asks or the message being written.

use std::time::Duration;

use app_core::feed::FeedAct;
use app_core::kit::ChatId;
use app_core::{
    Act, AgentExit, AwayReason, CardState, ChatPane, ChatProblem, ComposerWait, Notice, RowKind,
};
use app_phone::PhoneScreen;
use gui::el::{
    Align, El, Offer, by_hand, column, hosted, layers, mark, maybe, nothing, row, scroll, words,
};
use gui::geom::rect;
use gui::text::span;
use ui_format::ProsePart;
use ui_parts::feed::{leads, preview_of};
use ui_parts::look::{MEDIUM, SEMIBOLD};
use ui_parts::said::{dated, offer};
use ui_parts::{around, icons, middle, writing};

use crate::asks::{asks, keys_in_use};
use crate::bar::Parent;
use crate::composer::{device, over_message, writes_in};
use crate::controls::{Tone, button, cross, panel};
use crate::does::Do;
use crate::feed::{feed, notice};
use crate::look::*;
use crate::sandboxes::notice_panel;
use crate::{FromApp, HERE, OVERVIEW_TAB};

/// Between what stands over the end of the rows and what is under it.
const FOOT: f32 = 10.0;
/// The edge the overview is pulled in by, at its narrowest.
const TAB: [f32; 2] = [15.0, 40.0];
/// What is left of the rows over something asked at length.
const GLIMPSE: f32 = 48.0;
/// How much of the foot what stands over the message, or over an ask, has
/// where there is not room for both.
const OVER: f32 = 0.25;

/// `keys` is the asking, if any, that has the message take the keyboard on this
/// page.
pub fn chat(screen: &PhoneScreen, id: &ChatId, keys: Option<u64>, app: &FromApp) -> El<Do> {
    let Some(chat) = screen.chats.get(id) else {
        return nothing();
    };
    let look = app.look;
    let [top, right, bottom, left] = app.around.clear();
    let parent = Parent::of(chat);
    let line = look.grown(30.0);
    let under_line = if parent.is_some() { line + 8.0 } else { 0.0 };
    let head = top + under_line;
    let clear = [head + 8.0, right + MARGIN, 0.0, left + MARGIN];
    // An ask takes the composer's place, but for one whose agent has exited:
    // a message starts that again.
    let asked = chat.asks.as_ref().map(|asks| &asks.card.state);
    let writes = asked.is_none_or(|state| *state == CardState::Dismissed);
    // The most there is for all of the foot.
    let tall = app.around.height as f32 / app.around.scale;
    let most = tall - bottom - FOOT - head - GLIMPSE;
    let written = writes.then_some(most - most * OVER);
    let foot = column([
        maybe(chat.asks.as_ref(), |view| {
            let leads = leads(id, &preview_of(chat));
            let stop = &chat.composer.stop;
            asks(app, id, view, stop, leads)
        }),
        maybe(written, |most| writes_in(id, chat, keys, most, app)),
    ])
    .gap(8.0);
    // It scrolls where the screen is too short for all of it: what one
    // answers or writes in stays whole.
    let over = column([
        held(look, chat),
        notices(look, chat),
        maybe(chat.sandbox.as_ref(), |it| {
            notice_panel(look, &dated(it, app.now))
        }),
        maybe(waits_for_its_device(chat), |it| notice_panel(look, &it)),
        maybe(chat.keys_in_use.as_ref(), |it| keys_in_use(look, it)),
        maybe(writes.then_some(()), |()| over_message(look, chat)),
    ]);
    let over = over.gap(8.0).pad_xy(FLOATS_IN, 8.0);
    let over = scroll("over the foot", over).fades(GROUND);
    let fade = column([]).fade_down(GROUND.alpha(0, 0), GROUND);
    let fade = column([
        fade.height(16.0).unfelt(),
        column([]).fill(GROUND).grow_down(),
    ]);
    // Android's rows end over what floats at their end, and an iPhone's go
    // on behind it.
    let ends_over = look.system == System::Android;
    let kids = [
        feed(id, chat, app, clear).id("feed"),
        column([maybe(blank(chat), |said| notice(look, said))]).unfelt(),
        fade,
        to_newest(look, id, chat).id("to newest"),
        column([maybe(parent.filter(|_| ends_over), |parent| {
            row([
                match parent.waits {
                    true => column([]).size(8.0, 8.0).round(4.0).fill(ACCENT).stiff(),
                    false => mark(icons::ARROW_UP_LEFT, look.grown(13.0), FAINT).stiff(),
                },
                words(span(parent.said, look.caption.weight(MEDIUM), INK)).lines(1),
            ])
            .gap(6.0)
            .height(line)
            .pad_xy(12.0, 0.0)
            .fill(RAISED)
            .border(look.hair, LINE)
            .round(line / 2.0)
            .held(HELD)
            .press(parent.does)
        })]),
        // In the order they are read, down the screen.
        over,
        foot,
        // Last, so that nothing is painted over it, which would be a surface
        // more.
        column([maybe(chat.card.as_ref(), |_| {
            let [wide, tall] = TAB;
            hosted(OVERVIEW_TAB).size(wide, tall)
        })]),
    ];
    let page = by_hand(kids, move |room| {
        let Some(height) = room.height else {
            return 0.0;
        };
        let (across, wide) = (room.width, room.width - left - right);
        let floats = wide - 2.0 * FLOATS_IN;
        let ends = height - bottom - FOOT;
        // With the room over and under it, which is there for nothing too.
        let over = room.height_at(5, wide) - 16.0;
        let least = if over > 0.0 {
            over.min(most * OVER)
        } else {
            0.0
        };
        let foot = room.height_at(6, floats).min(most - least);
        let over = over.min(most - foot);
        let rows = ends - foot - if over > 0.0 { over + 8.0 } else { 0.0 };
        room.put(0, rect(0.0, 0.0, across, rows));
        room.put(
            1,
            rect(left + MARGIN, head, wide - 2.0 * MARGIN, rows - head),
        );
        let one = room.natural(3);
        let tall = room.height_at(3, one);
        let middle = (left + (wide - one) / 2.0).round();
        room.put(3, rect(middle, rows - FOOT - tall, one, tall));
        let fades = match ends_over && tall > 0.0 {
            true => tall + 2.0 * FOOT,
            false => 0.0,
        };
        room.put(2, rect(0.0, rows - fades - 16.0, across, fades + 16.0));
        room.put(6, rect(left + FLOATS_IN, ends - foot, floats, foot));
        if over > 0.0 {
            room.put(5, rect(left, rows - 8.0, wide, over + 16.0));
        }
        let named = room.natural(4).min(floats);
        room.put(4, rect(left + FLOATS_IN, top, named, line));
        let [wide, tall] = TAB;
        room.put(7, rect(across - wide, rows - FOOT - tall, wide, tall));
        height
    })
    .grow();
    announcing(page, chat)
}

/// The agent's newest finished reply is said to a screen reader as it comes,
/// by itself. Not while the chat is still being read in, whose replies are not
/// news.
fn announcing(page: El<Do>, chat: &ChatPane) -> El<Do> {
    if chat.feed.loading {
        return page;
    }
    let newest = chat.rows.iter().rev().find_map(|row| match &row.kind {
        RowKind::Prose {
            text,
            streaming: false,
            working_note: false,
        } => Some((row, text)),
        _ => None,
    });
    let Some((row, text)) = newest else {
        return page.announces("no reply", "");
    };
    let words: Vec<_> = text.iter().filter_map(ProsePart::source).collect();
    page.announces(&row.id, words.join("\n"))
}

/// How long a chat's page stands as it is though nothing happens: what the
/// agent is at says for how many seconds.
pub fn stands_for(screen: &PhoneScreen, id: &ChatId, now_ms: i64) -> Option<Duration> {
    let view = &screen.chats.get(id)?.feed;
    let timed = view.live.as_ref().is_none_or(|live| live.timed);
    let activity = view.activity.as_ref().filter(|_| timed)?;
    let more = around::activity_stands_for(activity, now_ms)?;
    Some(Duration::from_millis(more.unsigned_abs()))
}

/// Why there is nothing of the chat to read yet.
fn blank(chat: &ChatPane) -> Option<String> {
    if !chat.rows.is_empty() || chat.feed.loading || chat.feed.nothing_yet {
        return None;
    }
    let Some(ComposerWait::HostAway { host, away }) = &chat.composer.wait else {
        return None;
    };
    // Said over the message instead.
    if waits_for_its_device(chat).is_some() {
        return None;
    }
    let host = host.as_deref().unwrap_or(device(chat));
    Some(match away {
        AwayReason::DeviceRevoked => {
            format!("{host} unpaired {HERE}. Pair again to see this chat.")
        }
        AwayReason::DeviceSignedOut => format!(
            "This phone is signed out, so {host} is out of reach. This chat fills in when you \
             sign in again."
        ),
        AwayReason::RelayNeedsPro => format!(
            "{host} is away because reaching it from another network needs Pro. This chat fills \
             in once it can be reached."
        ),
        AwayReason::Offline => {
            format!("{host} is offline. This chat fills in when it is back.")
        }
    })
}

/// The way back to the newest row, for a reader in the chat's history.
fn to_newest(look: &Look, id: &ChatId, chat: &ChatPane) -> El<Do> {
    let view = &chat.feed;
    if view.following || chat.rows.is_empty() {
        return column([]);
    }
    let does = Act::Feed(id.clone(), FeedAct::ToNewest);
    let what = match view.new_activity {
        false => middle(mark(icons::ARROW_DOWN, 20.0, INK))
            .size(44.0, 44.0)
            .name("Go to newest"),
        true => row([
            mark(icons::ARROW_DOWN, look.grown(16.0), INK),
            words(span("New activity", look.detail.weight(SEMIBOLD), INK)).lines(1),
        ])
        .gap(7.0)
        .height(44.0)
        .pad_xy(16.0, 0.0),
    };
    let what = what
        .fill(RAISED)
        .held(HELD)
        .border(look.hair, LINE)
        .round(22.0)
        .press(Offer::Ready(does.into()));
    layers([match look.floating() {
        Some(shadow) => what.shadow(shadow),
        None => what,
    }])
}

/// The agent is settled once its device is back.
fn held(look: &Look, chat: &ChatPane) -> El<Do> {
    let card = chat.agent.card.as_ref().filter(|card| card.close_held);
    maybe(card, |card| {
        let said = format!("Settle held · sends when {} is back", card.host);
        let cancel = chat.agent.menu.as_ref();
        let cancel = cancel.map_or(Offer::Hidden, |menu| offer(&menu.cancel_settle));
        let said = row([
            mark(icons::CLOCK, look.grown(18.0), MUTED).stiff(),
            words(span(said, look.detail, INK)).grow(),
            button(look, "Cancel", Tone::Beside, cancel).stiff(),
        ])
        .gap(10.0)
        .pad_xy(14.0, 8.0);
        panel(look, [said])
    })
}

/// That its device is away, over a message that can't be sent to it. An empty
/// field says so itself.
fn waits_for_its_device(chat: &ChatPane) -> Option<Notice> {
    let is_away = matches!(chat.composer.wait, Some(ComposerWait::HostAway { .. }));
    let problem = chat.feed.problem.as_ref();
    let said = problem.filter(|_| is_away && !chat.composer.blank)?;
    Some(Notice {
        title: around::problem(said, false, HERE)?,
        waits: true,
        ..Notice::default()
    })
}

/// What was not done, over what it was asked with. Why the chat is not
/// current is said by the field and the system's bar, but for how its agent
/// ended.
fn notices(look: &Look, chat: &ChatPane) -> El<Do> {
    let view = &chat.feed;
    let agent = chat.agent.card.as_ref();
    let agent = agent.map_or("", |card| &card.provider_name);
    let resumes = chat.composer.mode == ui_state::Composer::Resume;
    let ended = view.problem.as_ref().filter(|problem| {
        let (ChatProblem::Exited(exit) | ChatProblem::ExitedAway { exit, .. }) = problem else {
            return false;
        };
        matches!(exit, AgentExit::Failed { .. })
    });
    let ended = ended.and_then(|it| around::problem(it, resumes, HERE));
    let gone = chat.gone.map(|gone| around::gone(gone).to_owned());
    let not_sent = chat.composer.notice.as_ref().map(|it| {
        let away = offer(&chat.composer.put_away_notice);
        (writing::notice(it, agent), away)
    });
    let opening = view.opening.as_ref();
    let not_opened = opening.and_then(|it| {
        let said = format!("It couldn’t be opened: {}", it.failed.as_ref()?);
        Some((said, offer(&it.put_away)))
    });
    let not_read = view.not_read.as_ref().map(around::not_read);
    let not_done = chat.card.as_ref().and_then(|card| card.not_done.as_ref());
    let not_done = not_done.map(|it| (writing::not_done(it), offer(&it.put_away)));
    let plain = |said: String| (said, Offer::Hidden);
    let all = [
        gone.or(ended).map(plain),
        not_sent,
        not_opened,
        not_read.map(plain),
        not_done,
    ];
    let all = all.into_iter().flatten().map(|(said, away)| {
        row([
            words(span(said, look.detail, REMOVED)).selects().grow(),
            cross(look, "Dismiss", away).level(Align::Start),
        ])
        .gap(8.0)
        .pad_xy(6.0, 0.0)
    });
    let all: Vec<_> = all.collect();
    match all.is_empty() {
        true => nothing(),
        false => column(all).gap(4.0),
    }
}
