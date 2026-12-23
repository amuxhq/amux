//! Where a message to the agent is written.

use app_core::composer::SendOrStop;
use app_core::kit::{self, ChatId, FileId, KeysTarget, KeysWanted};
use app_core::message::{self, MessageAct};
use app_core::{ChatPane, FieldId};
use gui::edit::{Edit, Given, Text};
use gui::el::{El, Offer, column, layers, mark, nothing, row, space, words};
use gui::field::{Chip, Look, field};
use gui::text::span;
use gui::window::{Clip, Key};

use crate::controls::{field_frame, icon_button, typed_in};
use crate::theme::*;
use crate::words::{chip_icon, chip_words, message_hint, offer};
use crate::{Do, Message, icons, middle};

pub fn composer(id: &ChatId, chat: &ChatPane, keys: Option<&KeysWanted>) -> El<Do> {
    let view = &chat.composer;
    let Some(draft) = &view.field else {
        return nothing();
    };
    let to = Message::Chat(id.clone());
    let host = chat.agent.card.as_ref().map(|card| &*card.host);
    let working = !matches!(view.button, SendOrStop::Send(_));
    let hint = message_hint(view.wait.as_ref(), host.unwrap_or_default(), working);
    let mut written = message_field(("draft", id), &to, draft).placeholder(hint);
    for (key, does) in [(Key::Up, &view.keys.up), (Key::Down, &view.keys.down)] {
        // One the core has nothing for is the field's own.
        if *does != kit::Offer::Hidden {
            written = written.on(key, offer(does).ready().cloned());
        }
    }
    // Tab picks what is listed over the message or does nothing: whoever
    // presses it there expects words to be filled in, not to leave them.
    // Shift Tab leaves.
    let written = written.on(Key::Tab, offer(&view.keys.tab).ready().cloned());
    let written = written.on(Key::Enter, offer(&view.keys.enter).ready().cloned());
    let attach = Do::PickFiles(to);
    let name = format!("Attach files for {}", chat.agent.name);
    let attach = icon_button(icons::PAPERCLIP, &name, "", Offer::Ready(attach));
    let written = written
        .el(view.chips.iter().map(chip))
        .pads([14.0, 16.0, 4.0, 16.0])
        .name("Message");
    let at = KeysTarget::Field(FieldId::Message(id.clone()));
    field_frame(column([
        typed_in(written, at, keys),
        row([attach, space(), send(&view.button)]).pads([0.0, 8.0, 8.0, 8.0]),
    ]))
    .round(PANEL)
    .shadow(LYING)
}

/// A field for a message to an agent, whether there is one yet or not.
pub fn message_field(
    key: impl std::hash::Hash,
    to: &Message,
    draft: &kit::Given,
) -> gui::field::Field<Do> {
    const LOOK: Look = Look {
        set: READING,
        leading: 6.0,
        ink: TEXT,
        placeholder: TERTIARY,
        caret: TEXT,
        wash: WASH,
        idle_wash: IDLE_WASH,
    };
    let given = Given {
        rev: draft.rev,
        text: Text {
            words: draft.words.text.clone(),
            chips: draft.words.files.iter().map(|it| it.0.into()).collect(),
        },
    };
    let typed = to.clone();
    let taken = to.clone();
    let field = field(key, given, LOOK, move |edit| {
        Do::Core(typed.write(MessageAct::Typed(core_edit(edit))))
    });
    field.lines(2, 12).takes(move |clip, over| {
        let over = over.start as u32..over.end as u32;
        if let Some(text) = long_paste(clip) {
            let attach = MessageAct::AttachText {
                text,
                at: Some(over.start),
                over: over.end - over.start,
            };
            return Some(Do::Core(taken.write(attach)));
        }
        let words = clip.files.is_empty() && (clip.picture.is_none() || clip.text.is_some());
        (!words).then(|| Do::Attach {
            to: taken.clone(),
            over: Some(over),
            clip: clip.clone(),
        })
    })
}

/// Words too many to stand in the message, which go with it as a file.
fn long_paste(clip: &Clip) -> Option<String> {
    let text = clip.text.as_ref().filter(|_| clip.files.is_empty())?;
    ui_format::pastes_as_attachment(text).then(|| text.clone())
}

/// What a field says was typed, as the core takes it.
pub fn core_edit(edit: Edit) -> kit::Edit {
    kit::Edit {
        rev: edit.rev,
        start: edit.range.start as u32,
        end: edit.range.end as u32,
        words: kit::Words {
            text: edit.with.words,
            files: edit
                .with
                .chips
                .iter()
                .map(|id| FileId(*id as u32))
                .collect(),
        },
    }
}

/// A file among the words, no taller than their line.
fn chip(chip: &message::Chip) -> Chip<Do> {
    let (name, detail) = chip_words(&chip.view);
    let ink = if chip.attaching { TERTIARY } else { TEXT };
    let el = row([
        mark(chip_icon(&chip.view), 12.0, SECONDARY),
        words(span(name.clone(), BODY, ink)).lines(1),
        words(span(detail, SMALL, SECONDARY)).lines(1).stiff(),
    ])
    .gap(5.0)
    .height(19.0)
    .pad_xy(6.0, 0.0)
    .most_width(280.0)
    .fill(CHIP)
    .round(TAG);
    Chip {
        id: chip.file.0.into(),
        name,
        el,
    }
}

/// Sends, or stops the agent while it works and nothing is written.
fn send(button: &SendOrStop) -> El<Do> {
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
