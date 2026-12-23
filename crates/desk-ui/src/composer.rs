//! Where a message to the agent is written.

use app_core::composer::{ComposerView, SendOrStop};
use app_desk::DeskIntent;
use gui::el::{El, Offer, column, layers, mark, nothing, row, space, words};
use gui::text::span;

use crate::theme::*;
use crate::words::{message_hint, offer};
use crate::{icons, middle};

#[derive(Clone, PartialEq)]
pub struct Composing {
    pub composer: ComposerView,
    /// The agent's name, and the device it runs on.
    pub agent: String,
    pub host: String,
}

pub fn composer(composing: &Composing) -> El<DeskIntent> {
    let view = &composing.composer;
    let Some(field) = &view.field else {
        return nothing();
    };
    let working = !matches!(view.button, SendOrStop::Send(_));
    let written = match view.blank {
        true => {
            let hint = message_hint(view.wait.as_ref(), &composing.host, working);
            words(span(hint, READING, TERTIARY))
        }
        false => words(span(field.words.text.clone(), READING, TEXT)).lines(12),
    };
    let attach = middle(mark(icons::PAPERCLIP, 16.0, SECONDARY))
        .size(BUTTON, BUTTON)
        .hover(HOVER)
        .held(PRESSED)
        .round(CONTROL)
        .name(format!("Attach files for {}", composing.agent))
        .help("Attach files")
        .press(Offer::Off("Not yet".to_owned()));
    column([
        written
            .leading(6.0)
            .pads([14.0, 16.0, 4.0, 16.0])
            .least(0.0, 68.0),
        row([attach, space(), send(&view.button)]).pads([0.0, 8.0, 8.0, 8.0]),
    ])
    .fill(RAISED)
    .border(1.0, LINE)
    .round(PANEL)
    .shadow(LYING)
}

/// Sends, or stops the agent while it works and nothing is written.
fn send(button: &SendOrStop) -> El<DeskIntent> {
    let (name, keys, does) = match button {
        SendOrStop::Send(does) => ("Send", "↩", does),
        SendOrStop::Queue(does) => ("Queue", "↩", does),
        SendOrStop::Stop(does) => ("Stop", "⌘.", does),
    };
    let does = offer(does);
    let ready = does.ready().is_some();
    let ink = if ready { ON_PRIMARY } else { SECONDARY };
    let icon = match button {
        SendOrStop::Stop(_) => layers([]).size(9.0, 9.0).round(2.0).fill(ink),
        _ => mark(icons::SEND, 14.0, ink),
    };
    middle(icon)
        .size(BUTTON, BUTTON)
        .fill(if ready { PRIMARY } else { UNREADY })
        .round(BUTTON / 2.0)
        .name(name)
        .help(format!("{name} ({keys})"))
        .press(does)
}
