//! A terminal beside its chat: where its shell is and what can be done with
//! it, what there is to say of it, and its cells.

#[cfg(test)]
mod tests;

use app_core::kit::{ChatId, KeysTarget, KeysWanted};
use app_core::terminals::{
    NameAsk, TerminalLines, TerminalScreenView, TerminalSized, TerminalState, TerminalsAct,
    TerminalsView,
};
use app_core::{Act, FieldId, Offer as Offered};
use gui::el::{Align, El, Item, Offer, column, layers, mark, maybe, nothing, row, slot, words};
use gui::text::span;
use gui::window::{Key, Shortcut};
use ui_parts::grid::{Grid, Typing};

use super::{Of, menu_button};
use crate::controls::{Controls, Tone, alert, button, harmless, spinner, typed_in};
use crate::fields::{boxed, line_field};
use crate::menus::new_terminal;
use crate::theme::*;
use crate::words::{fleet, offer, terminal as say};
use crate::{Do, icons, middle};

/// The room beside the cells, where commands are marked.
const GUTTER: f32 = 16.0;
/// How large its letters are beside those of code: a little smaller, for a
/// line of eighty to fit beside a chat.
const OF_CODE: f32 = 12.0 / 14.0;

/// What a terminal is drawn from.
struct Look<'a> {
    chat: &'a ChatId,
    view: u64,
    terminals: &'a TerminalsView,
    lines: &'a TerminalLines,
    keys: Option<&'a KeysWanted>,
    code_size: f32,
    dark: bool,
    mac: bool,
}

pub(super) fn terminal(of: &Of<'_>, view: u64) -> El<Do> {
    maybe(of.chat.terminals.as_ref(), |terminals| {
        pane(&Look {
            chat: of.id,
            view,
            terminals,
            lines: &of.chat.terminal,
            keys: of.desk.pages.keys.as_ref(),
            code_size: of.desk.frame.code_size as f32,
            dark: of.dark,
            mac: of.mac,
        })
    })
}

fn pane(look: &Look<'_>) -> El<Do> {
    let (view, terminals) = (look.view, look.terminals);
    let screen = terminals.screen.as_ref().filter(|it| it.view == view);
    let tab = terminals.tabs.iter().find(|tab| tab.view == view);
    let state = screen.map(|it| &it.state).or(tab.map(|tab| &tab.state));
    let ended = matches!(state, Some(TerminalState::Ended { .. }));
    let folder = tab.and_then(|tab| tab.shell.as_ref());
    let folder = folder.map_or(String::new(), |shell| fleet::folder(&shell.cwd));
    let under = match state {
        _ if !ended && screen.is_some_and(|it| it.unsent) => say::UNSENT.to_owned(),
        Some(TerminalState::Lost) => say::RECONNECTING.to_owned(),
        _ => folder,
    };
    let bar = row([
        words(span(under, SMALL, SECONDARY)).cut_start().grow(),
        maybe(screen.filter(|it| it.views > 1), |_| {
            mark(icons::DEVICES, 14.0, TERTIARY)
                .stiff()
                .name(say::SHARED)
                .help(say::SHARED)
        }),
        menu_button(icons::ELLIPSIS, "More", more(look, screen)),
    ])
    .gap(8.0)
    .height(36.0)
    .pads([0.0, 8.0, 0.0, GUTTER]);
    let problem = maybe(terminals.problem.as_ref(), |problem| {
        let away = middle(mark(icons::X, 12.0, SECONDARY))
            .size(20.0, 20.0)
            .stiff()
            .round(TAG)
            .name("Dismiss")
            .help("Dismiss")
            .pressable(offer(&terminals.dismiss));
        strip(28.0, say::not_done(problem), away)
    });
    let sized = match screen.map(|it| &it.sized) {
        Some(TerminalSized::For { device, take }) if !ended => {
            let take = link("Use This Window", offer(take));
            strip(28.0, say::sized_for(device), take)
        }
        _ => nothing(),
    };
    let end = match state {
        Some(TerminalState::Ended { exit_code }) => {
            let new = maybe(screen, |it| link("New Terminal", offer(&it.new)));
            strip(32.0, say::ended(*exit_code), new)
        }
        _ => nothing(),
    };
    column([bar, problem, sized, cells(look, screen, state), end]).grow_down()
}

/// The cells, and over them that nothing is there yet, or why.
fn cells(
    look: &Look<'_>,
    screen: Option<&TerminalScreenView>,
    state: Option<&TerminalState>,
) -> El<Do> {
    let grid = maybe(screen, |screen| {
        let grid = Grid {
            chat: look.chat.clone(),
            screen: screen.clone(),
            lines: look.lines.clone(),
            size: look.code_size * OF_CODE,
            gutter: GUTTER,
            ground: CONTENT,
            dark: look.dark,
            typed: Typing::Here,
        };
        let grid = slot(("terminal", look.chat, look.view), grid)
            .name("Terminal")
            .fade(match state {
                Some(TerminalState::Lost) => 0.45,
                _ => 1.0,
            });
        let at = KeysTarget::Terminal(look.chat.clone(), look.view);
        typed_in(grid, at, look.keys)
    });
    let over = match state {
        Some(TerminalState::Failed { why }) => {
            let again = screen.map_or(Offer::Hidden, |it| offer(&it.try_again));
            let said = words(span(say::problem(why), BODY, SECONDARY));
            middle(
                column([
                    said.lines_stand(Align::Middle).side(Align::Middle),
                    button("Try Again", Tone::Primary, again).side(Align::Middle),
                ])
                .gap(10.0)
                .pad_xy(24.0, 0.0),
            )
        }
        Some(TerminalState::Making) | None => middle(spinner("Starting the terminal")),
        Some(TerminalState::Coming) if look.lines.is_empty() => {
            middle(spinner("Loading the terminal"))
        }
        _ => nothing(),
    };
    layers([grid, over]).grow_down().clip()
}

/// Something to say across the pane, and what to do about it.
fn strip(tall: f32, said: String, does: El<Do>) -> El<Do> {
    row([
        words(span(said, SMALL, SECONDARY)).lines(1).grow(),
        does.stiff(),
    ])
    .gap(8.0)
    .height(tall)
    .pad_xy(12.0, 0.0)
    .fill(WELL)
}

fn link(name: &str, does: Offer<Do>) -> El<Do> {
    middle(words(span(name.to_owned(), SMALL.weight(MEDIUM), ACCENT)).lines(1))
        .height(20.0)
        .round(TAG)
        .name(name)
        .press(does)
}

fn more(look: &Look<'_>, screen: Option<&TerminalScreenView>) -> Vec<Item<Do>> {
    let item = |name: &str, offer: Offer<Do>, shortcut: Option<Shortcut>| Item::Do {
        name: name.to_owned(),
        offer,
        ticked: false,
        shortcut,
    };
    let keys = Some(new_terminal(look.mac));
    let mut menu = vec![item("New Terminal", offer(&look.terminals.new), keys)];
    if let Some(it) = screen {
        // The core asks for the name first.
        let rename = match offer(&it.rename) {
            Offer::Ready(_) => {
                let ask = TerminalsAct::AskName { view: it.view };
                Offer::Ready(Act::Terminals(look.chat.clone(), ask).into())
            }
            other => other,
        };
        menu.extend([
            Item::Line,
            item("Rename…", rename, None),
            item("Send Screen to Chat", offer(&it.send_screen), None),
            item("End Terminal", offer(&it.end), None),
        ]);
    }
    menu
}

/// What the terminal beside the chat asks about before it is done.
pub fn asks<'a>(
    chat: &ChatId,
    terminals: &'a TerminalsView,
    keys: Option<&KeysWanted>,
) -> Option<(&'a Offered, El<Do>)> {
    if let Some(ask) = &terminals.naming {
        return Some((&ask.cancel, renames(chat, ask, keys)));
    }
    let screen = terminals.screen.as_ref()?;
    // Return typed at the shell as the question came must do neither.
    let answers = |name: &str, tone, no: &Offered, yes: &Offered| {
        vec![
            harmless("Cancel", offer(no)),
            button(name, tone, offer(yes)),
        ]
    };
    if let Some(ask) = &screen.paste {
        let answers = answers("Paste", Tone::Primary, &ask.keep, &ask.paste);
        let sheet = alert(say::paste(ask), say::PASTE_DETAIL.to_owned(), answers);
        return Some((&ask.keep, sheet));
    }
    let ask = screen.ending.as_ref()?;
    let answers = answers("End", Tone::Destroys, &ask.keep, &ask.end);
    let sheet = alert("End Terminal?".to_owned(), say::ends(ask), answers);
    Some((&ask.keep, sheet))
}

fn renames(chat: &ChatId, ask: &NameAsk, keys: Option<&KeysWanted>) -> El<Do> {
    let of = chat.clone();
    let typed = move |edit| Act::Terminals(of.clone(), TerminalsAct::Name(edit));
    let field = line_field(("rename terminal", chat, ask.view), &ask.name, BODY, typed)
        .placeholder("Name")
        .on(Key::Enter, offer(&ask.rename).ready().cloned());
    let at = KeysTarget::Field(FieldId::TerminalName(chat.clone()));
    let field = boxed(field, "Name", at, keys);
    crate::over::asks_name(
        "Rename Terminal",
        field,
        nothing(),
        [&ask.cancel, &ask.rename],
    )
}
