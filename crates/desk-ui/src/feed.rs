//! A chat's rows, and what stands around them in the same list: that older
//! ones are coming, messages on their way, what the agent is at.

use app_core::feed::FeedAct;
use app_core::kit::ChatId;
use app_core::{ActivityNotice, ChatPane, RowKind, TurnEnding, compaction_kind};
use gui::el::{Align, El, Offer, by_hand, column, mark, maybe, rich, row, words};
use gui::geom::rect;
use gui::text::span;
use ui_format::ProsePart;
use ui_parts::feed::{AtWork, Feed, What, replies};
use ui_parts::message::{Message, attached_to};
use ui_parts::prose::{aside, prose};
use ui_parts::said;

use crate::chat::column_in;
use crate::does::Do;
use crate::drawn::Drawn;
use crate::icons;
use crate::message::bubble;
use crate::step::{RING_X, RING_Y, RUN_LINE, run_line, step, working};
use crate::theme::*;
use crate::words::chat as says;

pub type Shown = ui_parts::feed::Shown<Do>;

/// How far below the top a message the reader is taken to stands.
const LANDS: f32 = 58.0;

/// The chat's rows, from its oldest to what the agent is at now. `card` says
/// that the chat's card stands beside them, where there is room.
pub fn feed(id: &ChatId, chat: &ChatPane, card: bool, now_ms: i64, drawn: &Drawn) -> El<Do> {
    let feed = Feed {
        id,
        chat,
        entries: &drawn.entries,
        pictures: drawn.pictures.all(),
        now_ms,
        lands: LANDS,
        run_line: RUN_LINE,
        shows_plans: false,
    };
    let list = ui_parts::feed::feed(feed, card, |card, what| in_column(*card, entry(what)));
    let list = list.el().pads([24.0, 0.0, 12.0, 0.0]);
    match chat.composer.field.is_some() && chat.gone.is_none() {
        true => {
            let id = id.clone();
            list.selects_with(move |words| replies(&id, words))
        }
        false => list.selects(),
    }
}

fn entry(what: &What<Do>) -> El<Do> {
    match what {
        What::Row(shown) => row_of(shown),
        What::Run(run) => run_line(run),
        What::Landing(landing) => {
            let message = Message {
                parts: &landing.prompt.text,
                open: false,
                toggle: None,
                of: &landing.of,
                leads: &landing.leads,
            };
            let caption = says::underway(landing.prompt.underway, &landing.device);
            bubble(&message, caption, 0)
        }
        What::Activity(at_work) => maybe(at_work.as_deref(), working_line),
        What::Older(older, device) => maybe(says::older(*older, device), |said| {
            let said = words(span(said, SMALL, TERTIARY)).aside();
            column([said.side(Align::Middle)]).height(28.0)
        }),
        What::Loading(device) => {
            let said = format!("Loading chat from {device}…");
            let said = words(span(said, ROW, SECONDARY)).lines(1).aside();
            let said = row([working(), said]).gap(12.0).height(20.0);
            column([said.side(Align::Middle)]).pads([39.0, 0.0, 1.0, 0.0])
        }
        What::NothingYet => {
            let said = "Nothing here yet. Write to the agent below to start.";
            let said = words(span(said, ROW, TERTIARY)).lines_stand(Align::Middle);
            column([said.aside().side(Align::Middle)]).pads([39.0, 0.0, 1.0, 0.0])
        }
    }
}

fn in_column(card: bool, what: El<Do>) -> El<Do> {
    by_hand([what], move |room| {
        let (x, width, _) = column_in(room.width, card);
        let height = room.height_at(0, width);
        room.put(0, rect(x, 0.0, width, height));
        height
    })
}

fn row_of(shown: &Shown) -> El<Do> {
    let what = match &shown.row.kind {
        RowKind::Prompt { text, steered } => {
            let detail = FeedAct::Detail(shown.row.id.clone());
            let message = Message {
                parts: text,
                open: shown.open,
                toggle: Some(shown.act(detail)),
                of: &shown.of,
                leads: &shown.leads(),
            };
            let caption = steered.then(|| "steered".to_owned());
            bubble(&message, caption, shown.lit)
        }
        RowKind::Prose {
            text, working_note, ..
        } => {
            let leads = shown.leads();
            let set = if *working_note { aside } else { prose };
            let parts = text.iter().map(|part| match part {
                ProsePart::Text(text) => set(&LOOK, &text.blocks, &leads),
                ProsePart::Attachment(view) => attached_to(&LOOK, &shown.of, view),
            });
            column(parts).gap(10.0).pads([0.0, 0.0, 14.0, 0.0])
        }
        RowKind::TurnLine(line) => fold(
            shown,
            line.turn,
            said::turn_line(line),
            line.outcome == TurnEnding::Failed,
            line.work.then_some(line.open),
            said::unfolding(line.unreachable, line.failed, line.loading, &shown.device),
        ),
        RowKind::EarlierWork {
            turn,
            open,
            loading,
            unreachable,
            failed,
        } => fold(
            shown,
            *turn,
            "Earlier work".to_owned(),
            false,
            Some(*open),
            said::unfolding(*unreachable, *failed, *loading, &shown.device),
        ),
        RowKind::Compaction {
            tokens_before,
            tokens_after,
            automatic,
            idle,
        } => {
            let kind = compaction_kind(*idle, *automatic);
            rule(said::compaction(*tokens_before, *tokens_after, kind))
        }
        RowKind::Boundary { kind, cause } => rule(said::boundary(*kind, cause)),
        _ => step(shown),
    };
    let closing = maybe(shown.row.closing.as_ref(), |closing| {
        let ink = if closing.failed { FAILURE } else { SECONDARY };
        let said = words(span(closing.words.clone(), ROW, ink));
        column([said]).pads([0.0, 0.0, 14.0, 0.0])
    });
    column([what, closing])
}

/// The line of a turn whose work folds away under it.
fn fold(
    shown: &Shown,
    turn: u64,
    said: String,
    failed: bool,
    open: Option<bool>,
    state: Option<String>,
) -> El<Do> {
    let ink = if failed { FAILURE } else { SECONDARY };
    let line = row([
        // The face sits low in its line: this puts the middle of its letters
        // at the arrow's.
        words(span(said, READING, ink))
            .lines(1)
            .pads([0.0, 0.0, 4.0, 0.0]),
        maybe(open, |open| {
            let icon = if open {
                icons::CHEVRON_DOWN
            } else {
                icons::CHEVRON_RIGHT
            };
            mark(icon, 12.0, TERTIARY).hover_ink(SECONDARY)
        }),
        maybe(state, |state| words(span(state, SMALL, TERTIARY)).lines(1)),
    ])
    .gap(6.0)
    .height(20.0);
    let line = match open {
        Some(open) => {
            let what = match shown.row.kind {
                RowKind::EarlierWork { .. } => "the earlier work",
                _ => "the turn’s work",
            };
            let does = if open { "Hide" } else { "Show" };
            let line = line
                .folds(open)
                .help(format!("{does} {what}"))
                .height(20.0 + 2.0 * RING_Y)
                .pad_xy(RING_X, RING_Y)
                .round(CONTROL)
                .press(Offer::Ready(shown.act(FeedAct::Turn(turn))));
            column([line]).pad_xy(-RING_X, -RING_Y)
        }
        None => line,
    };
    column([line, column([]).height(1.0).fill(LINE)])
        .gap(10.0)
        .pads([10.0, 0.0, 14.0, 0.0])
}

/// Words in the middle of a line across the chat.
fn rule(said: String) -> El<Do> {
    let line = || column([]).height(1.0).fill(LINE).grow();
    row([
        line(),
        words(span(said, CAPTION, TERTIARY)).lines(1),
        line(),
    ])
    .gap(10.0)
    .height(38.0)
}

fn working_line(at_work: &AtWork) -> El<Do> {
    let even = ROW.even_digits();
    let AtWork {
        notice,
        jobs,
        lacks,
        now_ms,
    } = at_work;
    let (said, clock) = says::activity(notice, *now_ms);
    let told = matches!(notice, ActivityNotice::BackgroundJobs { .. });
    let more = (*jobs > 0 && !told).then(|| format!("{jobs} in background"));
    let mut spans = vec![span(said, ROW, SECONDARY)];
    for more in [clock, more].into_iter().flatten() {
        spans.push(span(format!("  {more}"), even, TERTIARY));
    }
    let dot = row([working()]).pad_xy(6.0, 0.0);
    let at_work = row([dot, rich(spans).lines(1).aside()])
        .gap(12.0)
        .height(28.0);
    let lacks = maybe(lacks.as_ref(), crate::sandboxes::lacks);
    column([at_work, lacks]).pads([2.0, 0.0, 8.0, 0.0])
}

#[cfg(test)]
#[path = "feed_tests.rs"]
mod tests;
