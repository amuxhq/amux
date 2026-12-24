//! A terminal beside its chat: its cells, what there is to say of it, and the
//! keys a phone's keyboard has not.

use app_core::Act;
use app_core::kit::ChatId;
use app_core::terminals::{
    TerminalControlKey, TerminalRowKey, TerminalScreenView, TerminalSized, TerminalState,
    TerminalsAct,
};
use app_phone::PhoneScreen;
use gui::el::{Align, El, Offer, column, hosted, layers, mark, maybe, nothing, row, slot, words};
use gui::text::span;
use ui_parts::grid::{Grid, Typing};
use ui_parts::look::MEDIUM;
use ui_parts::said::offer;
use ui_parts::{icons, middle, terminal as say};

use crate::FromApp;
use crate::controls::{Tone, button, cross};
use crate::does::Do;
use crate::fields::Hosts;
use crate::look::*;
use crate::rows::{centred, waiting};

pub fn terminal(screen: &PhoneScreen, id: &ChatId, view: u64, app: &FromApp) -> El<Do> {
    let look = app.look;
    let chat = screen.chats.get(id);
    let Some((chat, terminals)) = chat.and_then(|chat| Some((chat, chat.terminals.as_ref()?)))
    else {
        return nothing();
    };
    let shown = terminals.screen.as_ref().filter(|it| it.view == view);
    let tab = terminals.tabs.iter().find(|tab| tab.view == view);
    let state = shown.map(|it| &it.state).or(tab.map(|tab| &tab.state));
    let ended = match state {
        Some(TerminalState::Ended { exit_code }) => Some(say::ended(*exit_code)),
        _ => None,
    };
    let up = app.around.phone.keyboard > 0.0;
    let grid = maybe(shown, |shown| {
        let grid = Grid {
            chat: id.clone(),
            screen: shown.clone(),
            lines: chat.terminal.clone(),
            size: look.code_size,
            gutter: match look.system {
                System::Iphone => 10.0,
                System::Android => 16.0,
            },
            ground: GROUND,
            dark: app.around.dark,
            typed: Typing::Beside {
                now: ended.is_none() && (up || app.attached),
            },
        };
        let grid = slot(("terminal", id, view), grid).name("Terminal");
        grid.fade(match state {
            Some(TerminalState::Lost | TerminalState::Ended { .. }) => 0.45,
            _ => 1.0,
        })
    });
    let typed = Hosts::Keys(id.clone(), view).number();
    let types = shown.is_some() && ended.is_none();
    // Nothing of it shows, and the keyboard needs it to be somewhere.
    let hands = types.then(|| {
        let raises = shown.is_some_and(|it| it.keyboard).then_some(typed);
        hosted(typed).size(1.0, 1.0).takes_keys(raises)
    });
    let hands = row([hands.unwrap_or_else(nothing)]).level(Align::Start);
    let cells = layers([
        grid,
        hands,
        in_place(look, shown, state, chat.terminal.is_empty()),
    ]);

    let problem = maybe(terminals.problem.as_ref(), |problem| {
        let away = cross(look, "Dismiss", offer(&terminals.dismiss));
        strip(look, say::not_done(problem), away)
    });
    let sized = match shown.map(|it| &it.sized) {
        Some(TerminalSized::For { device, take }) if ended.is_none() => {
            let take = link(look, "Use This Phone", offer(take));
            strip(look, say::sized_for(device), take)
        }
        _ => nothing(),
    };
    let foot = match (ended, shown) {
        (Some(ended), shown) => {
            let new = maybe(shown, |it| link(look, "New Terminal", offer(&it.new)));
            strip(look, ended, new)
        }
        // A keyboard of keys has them all.
        (None, Some(shown)) if up || !app.attached => keys(look, id, shown, typed, up),
        _ => nothing(),
    };
    let [top, right, bottom, left] = app.around.clear();
    column([
        problem,
        sized,
        cells
            .pads([4.0, 0.0, 0.0, 0.0])
            .grow_down()
            .clip()
            .leads_to_field(),
        foot,
    ])
    .pads([top, right, bottom, left])
    .grow_down()
}

/// Over the cells, that nothing is there yet or why nothing will be.
fn in_place(
    look: &Look,
    shown: Option<&TerminalScreenView>,
    state: Option<&TerminalState>,
    empty: bool,
) -> El<Do> {
    match state {
        Some(TerminalState::Failed { why }) => {
            let again = shown.map_or(Offer::Hidden, |it| offer(&it.try_again));
            let all = column([
                centred(&say::problem(why), look.body, MUTED),
                button(look, "Try Again", Tone::Beside, again).side(Align::Middle),
            ]);
            middle(all.gap(12.0).pad_xy(MARGIN, 0.0))
        }
        Some(TerminalState::Making) | None => middle(waiting(look, "Opening a terminal")),
        Some(TerminalState::Coming) if empty => middle(waiting(look, "Opening a terminal")),
        _ => nothing(),
    }
}

/// Something to say across the page, and what to do about it.
fn strip(look: &Look, said: String, does: El<Do>) -> El<Do> {
    let said = words(span(said, look.detail, MUTED));
    let said = if look.stacks() { said } else { said.lines(1) };
    row([said.grow(), does.stiff()])
        .gap(8.0)
        .least(0.0, look.grown(44.0))
        .pad_xy(MARGIN, 0.0)
}

fn link(look: &Look, name: &str, does: Offer<Do>) -> El<Do> {
    let said = span(name.to_owned(), look.detail.weight(MEDIUM), ACCENT);
    middle(words(said).lines(1))
        .least(0.0, look.grown(44.0))
        .held(HELD)
        .name(name)
        .press(does)
}

/// What a key says, and what a screen reader says of it.
fn said(key: TerminalRowKey, up: bool) -> (&'static str, &'static str) {
    match key {
        TerminalRowKey::Tab => ("Tab", "Tab"),
        TerminalRowKey::Right => ("→", "Right arrow"),
        TerminalRowKey::Up => ("↑", "Up arrow"),
        TerminalRowKey::Down => ("↓", "Down arrow"),
        TerminalRowKey::Left => ("←", "Left arrow"),
        TerminalRowKey::ControlC => ("^C", "Control C"),
        TerminalRowKey::Escape => ("Esc", "Escape"),
        TerminalRowKey::Control => ("Ctrl", "Control"),
        TerminalRowKey::Quit => ("q", "Q, quit"),
        TerminalRowKey::Space => ("Space", "Space"),
        TerminalRowKey::Keyboard if up => ("", "Hide keyboard"),
        TerminalRowKey::Keyboard => ("", "Show keyboard"),
    }
}

/// The keys over the keyboard. Control is on for one key once pressed, and
/// stays on pressed twice.
fn keys(look: &Look, id: &ChatId, shown: &TerminalScreenView, typed: u64, up: bool) -> El<Do> {
    // All of them have to fit across however large the person reads.
    let size = 15.0 * look.text.min(1.2);
    let view = shown.view;
    let does = |act| Do::from(Act::Terminals(id.clone(), act));
    let all = shown.keys.iter().map(|&key| {
        let (label, spoken) = said(key, up);
        let control = match key {
            TerminalRowKey::Control => shown.control,
            _ => TerminalControlKey::Off,
        };
        let (fill, ink) = match control {
            TerminalControlKey::Off => (SUNKEN, INK),
            _ => (INK, GROUND),
        };
        let icon = if up {
            icons::KEYBOARD_OFF
        } else {
            icons::KEYBOARD
        };
        // The longest word, which seven keys on a narrow phone leave less room.
        let size = match key {
            TerminalRowKey::Space => size.min(13.0),
            _ => size,
        };
        let label = match key {
            TerminalRowKey::Keyboard => mark(icon, 20.0, ink),
            _ => words(span(label, look.detail.sized(size).weight(MEDIUM), ink)).lines(1),
        };
        let stays = control == TerminalControlKey::Locked;
        let under = stays.then(|| {
            let bar = column([]).size(14.0, 2.0).round(1.0).fill(ink);
            column([bar.side(Align::Middle)])
                .pads([0.0, 0.0, 4.0, 0.0])
                .level(Align::End)
        });
        let tile = layers([middle(label), under.unwrap_or_else(nothing)])
            .height(40.0)
            .width(0.0)
            .grow()
            .round(8.0)
            .fill(fill)
            .held(HELD)
            .id(spoken_id(key));
        match key {
            TerminalRowKey::Keyboard => tile.name(spoken).hands_keys((!up).then_some(typed)),
            TerminalRowKey::Control => {
                let spoken = match control {
                    TerminalControlKey::Off => spoken,
                    TerminalControlKey::Armed => "Control, on for the next key",
                    TerminalControlKey::Locked => "Control, locked on",
                };
                let press = |double| does(TerminalsAct::Control { view, double });
                tile.name(spoken)
                    .press(Offer::Ready(press(false)))
                    .press_again(press(true))
            }
            _ => {
                let press = Offer::Ready(does(TerminalsAct::RowKey { view, key }));
                let tile = tile.name(spoken).press(press);
                match key {
                    TerminalRowKey::Up
                    | TerminalRowKey::Down
                    | TerminalRowKey::Left
                    | TerminalRowKey::Right
                    | TerminalRowKey::Space => tile.repeats(),
                    _ => tile,
                }
            }
        }
    });
    row(all.collect::<Vec<_>>()).gap(4.0).pad_xy(8.0, 4.0)
}

/// The same key whatever it says now.
fn spoken_id(key: TerminalRowKey) -> &'static str {
    match key {
        TerminalRowKey::Keyboard => "keyboard",
        key => said(key, false).1,
    }
}
