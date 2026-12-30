//! A chat's rows, and what stands around them in the same list: that older
//! ones are coming, messages on their way, what the agent is at.

use app_core::feed::FeedAct;
use app_core::kit::{ChatId, Older};
use app_core::{Act, ChatPane, RowKind, TurnEnding, compaction_kind};
use gui::el::{Align, El, Item, Offer, by_hand_wide, column, mark, maybe, rich, row, words};
use gui::geom::rect;
use gui::text::span;
use ui_format::ProsePart;
use ui_parts::feed::{AtWork, Feed, What, replies};
use ui_parts::message::{Message, attached_to, message};
use ui_parts::prose::{aside, prose};
use ui_parts::{around, icons, said};

use crate::FromApp;
use crate::controls::{Tone, button};
use crate::does::Do;
use crate::look::*;
use crate::step::{WORDS, cell, run_line, step, working};

pub type Shown = ui_parts::feed::Shown<Do>;

/// How far below what covers the top a message the reader is taken to stands.
const LANDS: f32 = 12.0;

/// The chat's rows, from its oldest to what the agent is at now. `clear` is
/// how far in from the list's sides what is read stands: the list itself goes
/// on behind the system's bars.
pub fn feed(id: &ChatId, chat: &ChatPane, app: &FromApp, clear: [f32; 4]) -> El<Do> {
    let look = app.look;
    let feed = Feed {
        id,
        chat,
        entries: &app.kept.entries,
        pictures: app.drawn.pictures.all(),
        now_ms: app.now.ms(),
        lands: clear[0] + LANDS,
        run_line: crate::step::run_line_height(look),
        shows_plans: true,
    };
    let takes_words = chat.composer.field.is_some() && chat.gone.is_none();
    let with = (look.clone(), id.clone(), takes_words);
    let list = ui_parts::feed::feed(feed, with, |(look, id, takes_words), what| {
        entry(look, id, *takes_words, what)
    });
    list.lifts().el().pads(clear).selects()
}

/// A message's words, selected apart from those of the rows around it: the
/// menu over them has all of the message to copy, and a reply where the chat
/// takes one.
fn read(what: El<Do>, parts: &[ProsePart], of: &ChatId, takes_words: bool) -> El<Do> {
    let source = parts.iter().filter_map(|part| match part {
        ProsePart::Text(text) => Some(text.source.trim()),
        ProsePart::Attachment(_) => None,
    });
    let source: Vec<_> = source.filter(|text| !text.is_empty()).collect();
    if source.is_empty() {
        return what;
    }
    let (source, of) = (source.join("\n\n"), of.clone());
    what.selects_with(move |words| {
        let reply = takes_words
            .then(|| replies(&of, words))
            .into_iter()
            .flatten();
        let reply = reply.filter(|item| !matches!(item, Item::Line));
        let copy = Item::new("Copy Message", Offer::Ready(Do::Copy(source.clone())));
        reply.chain([Item::Line, copy]).collect()
    })
}

fn entry(look: &Look, id: &ChatId, takes_words: bool, what: &What<Do>) -> El<Do> {
    match what {
        What::Row(shown) => row_of(look, takes_words, shown),
        What::Run(run) => run_line(look, run),
        What::Landing(landing) => {
            let message = Message {
                parts: &landing.prompt.text,
                open: false,
                toggle: None,
                of: &landing.of,
                leads: &landing.leads,
            };
            let caption = around::underway(landing.prompt.underway, &landing.device);
            bubble(look, &message, caption, 0)
        }
        What::Activity(at_work) => maybe(at_work.as_deref(), |it| working_line(look, it)),
        What::Older(older, device) => maybe(around::older(*older, device), |it| {
            let again = matches!(older, Older::Failed | Older::Unreachable).then(|| {
                let again = Act::Feed(id.clone(), FeedAct::Older);
                let again = Offer::Ready(again.into());
                row([button(look, "Try Again", Tone::Beside, again)]).side(Align::Middle)
            });
            column([notice(look, it), maybe(again, |again| again)])
        }),
        What::Loading(device) => notice(look, format!("Loading this chat from {device}…")),
        What::NothingYet => {
            let said = "Nothing here yet. Write to the agent below to start.";
            notice(look, said.to_owned())
        }
    }
}

/// Something said of the chat itself, in the middle of it.
pub fn notice(look: &Look, said: String) -> El<Do> {
    let said = words(span(said, look.detail, MUTED)).lines_stand(Align::Middle);
    column([said.aside().side(Align::Middle)]).pad_xy(0.0, 18.0)
}

fn row_of(look: &Look, takes_words: bool, shown: &Shown) -> El<Do> {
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
            let bubble = bubble(look, &message, caption, shown.lit);
            read(bubble, text, &shown.of.chat, takes_words)
        }
        RowKind::Prose {
            text, working_note, ..
        } => {
            let leads = shown.leads();
            let set = if *working_note { aside } else { prose };
            let parts = text.iter().map(|part| match part {
                ProsePart::Text(text) => set(&look.parts, &text.blocks, &leads),
                ProsePart::Attachment(view) => attached_to(&look.parts, &shown.of, view),
            });
            let said = column(parts).gap(8.0).pads([0.0, 0.0, 12.0, 0.0]);
            read(said, text, &shown.of.chat, takes_words)
        }
        RowKind::TurnLine(line) => {
            let fold = Fold {
                turn: line.turn,
                said: said::turn_line(line),
                failed: line.outcome == TurnEnding::Failed,
                open: line.work.then_some(line.open),
                state: said::unfolding(line.unreachable, line.failed, line.loading, &shown.device),
            };
            folds(look, shown, fold)
        }
        RowKind::EarlierWork {
            turn,
            open,
            loading,
            unreachable,
            failed,
        } => {
            let fold = Fold {
                turn: *turn,
                said: "Earlier work".to_owned(),
                failed: false,
                open: Some(*open),
                state: said::unfolding(*unreachable, *failed, *loading, &shown.device),
            };
            folds(look, shown, fold)
        }
        RowKind::Compaction {
            tokens_before,
            tokens_after,
            automatic,
            idle,
        } => {
            let kind = compaction_kind(*idle, *automatic);
            rule(look, said::compaction(*tokens_before, *tokens_after, kind))
        }
        RowKind::Boundary { kind, cause } => rule(look, said::boundary(*kind, cause)),
        _ => step(look, shown),
    };
    let closing = maybe(shown.row.closing.as_ref(), |closing| {
        let ink = if closing.failed { FAILURE } else { MUTED };
        let said = words(span(closing.words.clone(), look.detail, ink));
        column([said]).pad_xy(0.0, 6.0)
    });
    column([what, closing])
}

/// A message of the person's, on its own ground at the side they speak from.
/// `caption` stands under it: how it was sent, or what keeps it.
fn bubble(look: &Look, one: &Message<'_, Do>, caption: Option<String>, lit: u64) -> El<Do> {
    let held = message(&look.parts, one)
        .pad_xy(14.0, 10.0)
        .fill(SUNKEN)
        .round(BUBBLE);
    let held = match lit {
        0 => held,
        lit => held.flashes(LIT, (&one.of.chat, lit)),
    };
    let held = by_hand_wide(
        [held],
        |room| (room.least(0), room.natural(0)),
        |room| {
            let width = room.natural(0).min((room.width - 44.0).max(80.0));
            let height = room.height_at(0, width);
            room.put(0, rect(room.width - width, 0.0, width, height));
            height
        },
    );
    let caption = maybe(caption, |caption| {
        words(span(caption, look.caption, FAINT))
            .side(Align::End)
            .aside()
    });
    column([held, caption]).gap(6.0).pads([0.0, 0.0, 12.0, 0.0])
}

/// A turn whose work folds away under its line.
struct Fold {
    turn: u64,
    said: String,
    failed: bool,
    /// Whether it is open; nothing where there is no work to show.
    open: Option<bool>,
    state: Option<String>,
}

fn folds(look: &Look, shown: &Shown, fold: Fold) -> El<Do> {
    let ink = if fold.failed { FAILURE } else { MUTED };
    let line = row([
        words(span(fold.said, look.detail, ink)).lines(if look.stacks() { 3 } else { 1 }),
        maybe(fold.open, |open| {
            let icon = if open {
                icons::CHEVRON_DOWN
            } else {
                icons::CHEVRON_RIGHT
            };
            mark(icon, look.grown(13.0), FAINT)
        }),
        maybe(fold.state, |state| {
            words(span(state, look.caption, FAINT)).lines(1)
        }),
    ])
    .gap(8.0)
    .least(0.0, 44.0);
    let line = match fold.open {
        Some(open) => line
            .folds(open)
            .round(CONTROL)
            .press(Offer::Ready(shown.act(FeedAct::Turn(fold.turn)))),
        None => line,
    };
    let rule = column([]).height(look.hair).fill(LINE);
    column([line, rule]).pads([0.0, 0.0, 14.0, 0.0])
}

/// Words on a line across the chat, near its start.
fn rule(look: &Look, said: String) -> El<Do> {
    let line = || column([]).height(look.hair).fill(LINE);
    row([
        line().width(20.0).stiff(),
        words(span(said, look.caption, FAINT)).lines(2),
        line().grow(),
    ])
    .gap(10.0)
    .pads([4.0, 0.0, 14.0, 0.0])
}

fn working_line(look: &Look, at_work: &AtWork) -> El<Do> {
    let (said, clock) = around::activity(&at_work.notice, at_work.now_ms);
    let told = matches!(
        at_work.notice,
        app_core::ActivityNotice::BackgroundJobs { .. }
    );
    let jobs = at_work.jobs;
    let more = (jobs > 0 && !told).then(|| format!("{jobs} in background"));
    let mut spans = vec![span(said, look.detail, MUTED)];
    for more in [clock, more].into_iter().flatten() {
        let set = look.caption.even_digits();
        spans.push(span(format!("  {more}"), set, FAINT));
    }
    let at_work_now = row([cell(look, working()), rich(spans).aside().grow()])
        .gap(WORDS - 20.0)
        .cross(Align::Start);
    let lacks = maybe(at_work.lacks.as_ref(), |it| {
        crate::sandboxes::lacks(look, it)
    });
    column([at_work_now, lacks])
        .gap(4.0)
        .pads([0.0, 0.0, 14.0, 0.0])
}
