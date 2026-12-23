//! Where a message to the agent is written, and what stands over it: how to
//! sign in, the messages still waiting, the commands that match what is
//! written.

use app_core::composer::{CommandOffer, ComposerView, Dictation, SendOrStop};
use app_core::kit::{ChatId, Offer as Offered};
use app_core::review::ReviewAct;
use app_core::{Act, ChatPane, ControlsSummary, Lands, ReviewChip, Why};
use app_phone::PhoneScreen;
use gui::el::{
    Align, El, Item, Offer, by_hand_wide, column, hosted, layers, mark, maybe, nothing, rich, row,
    space, words,
};
use gui::geom::rect;
use gui::text::span;
use ui_parts::look::SEMIBOLD;
use ui_parts::marks::provider_mark;
use ui_parts::said::{Now, count_of, offer, when};
use ui_parts::{icons, middle, writing};
use ui_state::Composer as Mode;

use crate::controls::{Tone, button, icon_button, panel, round};
use crate::does::Do;
use crate::look::*;
use crate::{FromApp, HERE};

/// The number of the field a chat's message is written in, which the system
/// draws and says the height of.
pub const FIELD: u64 = 1;
/// The most lines of it that show.
const LINES: f32 = 8.0;

/// What the field says while nothing is written in it.
pub fn placeholder(screen: &PhoneScreen, id: &ChatId, now: &Now) -> String {
    let Some(chat) = screen.chats.get(id) else {
        return String::new();
    };
    let view = &chat.composer;
    if let (None, Mode::Send, Some(limit)) = (&view.wait, &view.mode, &view.limit) {
        let at = limit
            .resets_at_ms
            .map(|at| format!(" · resets {}", when(at, now)));
        return format!("Usage limit reached{}", at.unwrap_or_default());
    }
    let working = !matches!(view.button, SendOrStop::Send(_));
    writing::message_hint(view.wait.as_ref(), device(chat), working, HERE)
}

/// What the agent's device is called.
pub fn device(chat: &ChatPane) -> &str {
    chat.agent.card.as_ref().map_or("", |card| &card.host)
}

/// All that stands under the rows while nothing is asked.
pub fn composer(id: &ChatId, chat: &ChatPane, app: &FromApp) -> El<Do> {
    let (look, view) = (app.look, &chat.composer);
    let writes = match (&view.mode, &view.field) {
        (Mode::Native { .. }, _) => subagent(look, chat),
        (Mode::Ended, _) => {
            let agent = chat.agent.card.as_ref().map(|card| &*card.provider_name);
            let agent = agent.filter(|it| !it.is_empty()).unwrap_or("Its program");
            let said = format!("Ended · {agent} can’t reopen this conversation");
            words(span(said, look.detail, MUTED)).pad_xy(16.0, 14.0)
        }
        (_, None) => nothing(),
        (_, Some(_)) => written(look, id, chat),
    };
    let sign_in = maybe(view.sign_in.as_ref(), |view| {
        let (title, detail) = writing::sign_in(view, device(chat));
        note(look, title, &detail)
    });
    let start = maybe(chat.start.as_ref(), |start| {
        let title = "It isn’t known whether the agent started".to_owned();
        let detail = format!(
            "The connection dropped before {} answered. If it did start, this chat carries on.",
            device(chat)
        );
        let again = button(look, "Try Again", Tone::First, offer(&start.try_again));
        let back = button(look, "Cancel", Tone::Beside, offer(&start.take_back));
        let buttons = row([again.grow(), back.grow()]).gap(10.0);
        column([note(look, title, &detail), buttons]).gap(8.0)
    });
    column([
        sign_in,
        start,
        waiting(look, chat),
        commands(look, &view.commands),
        writes,
    ])
    .gap(8.0)
}

/// Something to know before writing, with code between backticks.
fn note(look: &Look, title: String, detail: &str) -> El<Do> {
    let mut code = true;
    let detail = detail.split('`').map(|part| {
        code = !code;
        let set = if code { look.small_mono } else { look.detail };
        span(part.to_owned(), set, MUTED)
    });
    let detail: Vec<_> = detail.collect();
    let said = row([
        mark(icons::CIRCLE_ALERT, look.grown(20.0), ACCENT).stiff(),
        column([
            words(span(title, look.body.weight(SEMIBOLD), INK)),
            rich(detail).selects(),
        ])
        .gap(3.0)
        .grow(),
    ])
    .gap(10.0)
    .cross(Align::Start)
    .pad(16.0);
    panel(look, [said])
}

/// Messages the agent has not taken yet: those queued behind its turn, then
/// those on their way or perhaps lost.
fn waiting(look: &Look, chat: &ChatPane) -> El<Do> {
    let view = &chat.composer;
    let queued = view.queue.iter().map(|one| {
        let (said, state) = writing::queued(one);
        let does = [
            (icons::CIRCLE_ARROW_UP, "Send Now", &one.send_now),
            (icons::PENCIL, "Take Back", &one.withdraw),
        ];
        waits(look, said, state, false, does)
    });
    let underway = view.underway.iter();
    let underway = underway.filter(|it| it.prompt.lands == Lands::Queue || writing::is_lost(it));
    let underway = underway.map(|one| {
        let (said, state) = writing::underway(one, device(chat));
        let does = [
            (icons::REFRESH_CW, "Send Again", &one.resend),
            (icons::X, "Discard", &one.discard),
        ];
        waits(look, said, state, writing::is_lost(one), does)
    });
    let rows: Vec<_> = queued.chain(underway).collect();
    if rows.is_empty() {
        return nothing();
    }
    let rows = rows.into_iter().enumerate().flat_map(|(at, row)| {
        let line = (at > 0).then(|| column([]).height(look.hair).fill(LINE));
        line.into_iter().chain([row])
    });
    panel(look, rows).name("Waiting messages")
}

fn waits(
    look: &Look,
    said: String,
    state: String,
    lost: bool,
    does: [(gui::brush::Drawing, &str, &Offered<Act, Why>); 2],
) -> El<Do> {
    let (icon, ink, quiet) = match lost {
        true => (icons::CIRCLE_ALERT, ACCENT, ACCENT),
        false => (icons::CLOCK, MUTED, FAINT),
    };
    let does =
        does.map(|(icon, name, does)| icon_button(look, icon, name, [40.0, 44.0], offer(does)));
    row([
        mark(icon, look.grown(18.0), ink).stiff(),
        column([
            words(span(said, look.body, INK)).lines(1),
            words(span(state, look.caption, quiet)).lines(2),
        ])
        .gap(2.0)
        .grow(),
        row(does).stiff(),
    ])
    .gap(12.0)
    .least(0.0, 52.0)
    .pads([8.0, 6.0, 8.0, 16.0])
}

/// The commands that match what is written.
fn commands(look: &Look, offered: &[CommandOffer]) -> El<Do> {
    if offered.is_empty() {
        return nothing();
    }
    let rows = offered.iter().map(|one| {
        let command = &one.command;
        let name = format!("{}{}", command.sigil, command.name);
        let mut head = vec![words(span(name, look.mono, INK)).lines(1)];
        if !command.argument_hint.is_empty() {
            let hint = span(command.argument_hint.clone(), look.small_mono, FAINT);
            head.push(words(hint).lines(1));
        }
        let detail = Some(&command.description).filter(|it| !it.is_empty());
        let detail = maybe(detail, |detail| {
            words(span(detail.clone(), look.detail, MUTED)).lines(1)
        });
        column([row(head).gap(6.0), detail])
            .gap(2.0)
            .least(0.0, 44.0)
            .pad_xy(14.0, 8.0)
            .held(HELD)
            .press(offer(&one.pick))
    });
    let rows = column(rows.collect::<Vec<_>>()).pad_xy(0.0, 4.0);
    panel(look, [rows]).clip().name("Commands")
}

/// A subagent its parent's program runs, which takes no messages.
fn subagent(look: &Look, chat: &ChatPane) -> El<Do> {
    let agent = chat.agent.card.as_ref().map(|card| &*card.provider_name);
    let agent = agent.filter(|it| !it.is_empty()).unwrap_or("Its parent");
    let stop = match &chat.composer.stop {
        Offered::Hidden => nothing(),
        Offered::Disabled(_) => words(span("Stopping…", look.detail, MUTED))
            .lines(1)
            .stiff(),
        Offered::Ready(_) => {
            let stop = offer(&chat.composer.stop);
            button(look, "Stop", Tone::Beside, stop).stiff()
        }
    };
    let said = row([
        mark(icons::GIT_BRANCH, look.grown(18.0), MUTED).stiff(),
        column([
            words(span(
                format!("{agent} runs this subagent"),
                look.body.weight(SEMIBOLD),
                INK,
            )),
            words(span("It takes no messages.", look.detail, MUTED)),
        ])
        .gap(2.0)
        .grow(),
        stop,
    ])
    .gap(12.0)
    .pad_xy(16.0, 14.0);
    panel(look, [said])
}

/// The field in its frame, with what goes with the message over it and the
/// controls under it.
fn written(look: &Look, id: &ChatId, chat: &ChatPane) -> El<Do> {
    let view = &chat.composer;
    let line = look.grown(22.0);
    let field = hosted(FIELD)
        .least(0.0, look.grown(30.0))
        .most_height(line * LINES)
        .name("Message");
    let attaching = view.chips.iter().any(|chip| chip.attaching);
    let attaching = attaching.then_some("Attaching…");
    let what = [
        maybe(heard(&view.dictation), |said| {
            words(span(said, look.caption, MUTED))
        }),
        maybe(view.comments.as_ref(), |chip| {
            comments(look, id, chat, chip)
        }),
        maybe(attaching, |said| words(span(said, look.caption, FAINT))),
        row([field]).cross(Align::Start),
        controls(look, id, chat),
    ];
    panel(
        look,
        [column(what).gap(10.0).pads([14.0, 16.0, 12.0, 16.0])],
    )
    .leads_to_field()
}

fn heard(dictation: &Dictation) -> Option<&'static str> {
    match dictation {
        Dictation::Off => None,
        Dictation::Starting => Some("Getting ready to listen. Your draft stays here."),
        Dictation::Listening => Some("Listening. Tap Stop Dictation when you’re done."),
        Dictation::Denied => {
            Some("Dictation needs microphone and speech access. You can allow them in Settings.")
        }
        Dictation::Unavailable => Some("Dictation isn’t available right now. You can keep typing."),
    }
}

/// The review's comments, which go with the next message.
fn comments(look: &Look, id: &ChatId, chat: &ChatPane, chip: &ReviewChip) -> El<Do> {
    let mut said = vec![span(
        format!("Review · {}", count_of(chip.comments, "comment")),
        look.caption,
        INK,
    )];
    if chip.moved {
        said.push(span(" · Written on older code", look.caption, MUTED));
    }
    let opens = Act::Review(id.clone(), ReviewAct::Open(None));
    let discard = match &chat.parts.review {
        Some(review) => offer(&review.discard),
        None => Offer::Ready(Act::Review(id.clone(), ReviewAct::AskDiscard).into()),
    };
    let chip = row([
        row([
            mark(icons::MESSAGE_SQUARE_TEXT, look.grown(16.0), ACCENT).stiff(),
            rich(said).lines(2),
        ])
        .gap(7.0)
        .press(Offer::Ready(opens.into())),
        crate::controls::cross(look, "Discard Drafts", discard),
    ])
    .gap(5.0)
    .pads([4.0, 5.0, 4.0, 9.0])
    .fill(ACCENT.alpha(31, 31))
    .border(1.0, ACCENT.alpha(89, 89))
    .round(16.0);
    row([chip, space()])
}

fn controls(look: &Look, id: &ChatId, chat: &ChatPane) -> El<Do> {
    let view = &chat.composer;
    let picks = |name: &str, does: Do| Item::Do {
        name: name.to_owned(),
        offer: Offer::Ready(does),
        ticked: false,
        shortcut: None,
    };
    let attach = round(look, "Attach", mark(icons::PLUS, 21.0, INK), WELL).menu(vec![
        picks("Photo", Do::PickPhotos(id.clone())),
        picks("File", Do::PickFiles(id.clone())),
    ]);
    let runs = maybe(chat.card.as_ref(), |card| {
        let agent = chat.agent.card.as_ref();
        let (provider, name) = agent.map_or(("", ""), |it| (&it.provider, &it.provider_name));
        let does = offer(&card.runs_on.settings);
        runs_on(look, [provider, name], &card.runs_on.controls, does)
    });
    let buttons = |runs: El<Do>| {
        row([
            attach,
            runs,
            space(),
            dictate(look, view),
            send(look, &view.button),
        ])
        .gap(10.0)
    };
    match look.stacks() {
        true => column([row([runs, space()]), buttons(nothing())]).gap(10.0),
        false => buttons(runs),
    }
}

/// The model the agent runs on, how hard it thinks, and any permission or
/// mode that is not its usual one. Where there is no room for all of it, how
/// hard it thinks goes first.
fn runs_on(
    look: &Look,
    [provider, name]: [&str; 2],
    controls: &ControlsSummary,
    does: Offer<Do>,
) -> El<Do> {
    let (model, rest) = writing::runs_on(controls, None);
    if model.is_empty() && rest.is_empty() && does == Offer::Hidden {
        return nothing();
    }
    let effort = controls.effort.is_some() as usize;
    let model = if model.is_empty() {
        name.to_owned()
    } else {
        model
    };
    let said = |rest: &[(String, bool)], effort: usize| {
        let mut said = vec![span(model.clone(), look.caption, INK)];
        for (at, (one, warns)) in rest.iter().enumerate() {
            let ink = match (at < effort, warns) {
                (true, _) => MUTED,
                (_, true) => REMOVED,
                _ => INK,
            };
            let apart = if at < effort { " " } else { " · " };
            said.push(span(format!("{apart}{one}"), look.caption, ink));
        }
        rich(said).lines(if look.stacks() { 3 } else { 1 })
    };
    let words = by_hand_wide(
        [said(&rest, effort), said(&rest[effort..], 0)],
        |room| (0.0, room.natural(0)),
        |room| {
            let kid = usize::from(room.natural(0) > room.width);
            let height = room.height_at(kid, room.width);
            room.put(kid, rect(0.0, 0.0, room.width, height));
            height
        },
    );
    row([
        maybe(provider_mark(provider, look.grown(13.0), INK), |mark| {
            mark.stiff()
        }),
        words,
        mark(icons::CHEVRON_DOWN, look.grown(12.0), FAINT).stiff(),
    ])
    .gap(5.0)
    .least(0.0, 34.0)
    .pad_xy(12.0, 0.0)
    .round(17.0)
    .fill(WELL)
    .held(HELD)
    .press(does)
}

fn dictate(look: &Look, view: &ComposerView) -> El<Do> {
    let does = offer(&view.dictate);
    if does == Offer::Hidden {
        return nothing();
    }
    let hears = matches!(view.dictation, Dictation::Starting | Dictation::Listening);
    let (name, icon) = match hears {
        true => ("Stop Dictation", mark(icons::STOP, 17.0, ACCENT)),
        false => ("Dictate", mark(icons::MIC, 21.0, INK)),
    };
    round(look, name, icon, WELL).press(does)
}

/// Sends, or stops the agent while it works and nothing is written.
fn send(look: &Look, button: &SendOrStop) -> El<Do> {
    let (name, does) = match button {
        SendOrStop::Send(does) => ("Send", does),
        SendOrStop::Queue(does) => ("Queue", does),
        SendOrStop::Stop(does) => ("Interrupt", does),
    };
    let does: Offer<Do> = offer(does);
    let (fill, ink) = match does {
        Offer::Ready(_) => (INK, GROUND),
        _ => (WELL.alpha(140, 140), FAINT.alpha(140, 140)),
    };
    let icon = match button {
        SendOrStop::Stop(_) => layers([]).size(10.0, 10.0).round(3.0).fill(ink),
        _ => mark(icons::SEND, 18.0, ink),
    };
    let button = round(look, name, middle(icon), fill);
    match does {
        Offer::Ready(_) => button.held(INK.alpha(200, 200)).press(does),
        _ => button.press(does),
    }
}
