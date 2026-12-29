//! Where a message to the agent is written, and what stands over it: why
//! something was not sent, how to sign in, and the messages still waiting.

use app_core::card::AskedOfAgent;
use app_core::composer::{CommandOffer, ComposerAct, SendOrStop};
use app_core::kit::{self, ChatId, FileId, KeysTarget, KeysWanted, Offer as Offered};
use app_core::message::{self, MessageAct};
use app_core::review::ReviewShown;
use app_core::{Act, ChatPane, Lands, ReviewChip, SignInView, Why};
use app_desk::PickerView;
use gui::color::Shade;
use gui::edit::{Edit, Given, Text};
use gui::el::{Align, El, Offer, column, layers, mark, maybe, nothing, rich, row, space, words};
use gui::field::{Chip, Look, Styled, field};
use gui::text::span;
use gui::window::accesskit::Role;
use gui::window::{Clip, Key};
use ui_format::draft_inks;
use ui_parts::card::STOPPING;
use ui_state::Composer as Mode;

use crate::controls::{Controls, Tone, button, cross_button, dismiss, icon_button, typed_in};
use crate::picker::runs_on;
use crate::pictures::{Here, Pictures, pictured};
use crate::theme::*;
use crate::words::composer::not_done;
use crate::words::fleet::called;
use crate::words::{chip_words, composer as says, count_of, here, keys_said, offer};
use crate::{Do, Message, icons, middle};

pub fn composer(
    id: &ChatId,
    chat: &ChatPane,
    keys: Option<&KeysWanted>,
    pictures: &Pictures,
    picker: Option<&PickerView>,
    mac: bool,
) -> El<Do> {
    let view = &chat.composer;
    let card = chat.agent.card.as_ref();
    let device = card.map_or("", |card| &card.host);
    let agent = card.map_or("", |card| &card.provider_name);
    let setting = (chat.card.as_ref())
        .and_then(|card| card.not_done.as_ref())
        .filter(|it| it.asked != AskedOfAgent::Stop);
    let notice = match (&view.notice, setting) {
        (Some(notice), _) => said(says::notice(notice, agent), offer(&view.put_away_notice)),
        (None, Some(it)) => said(not_done(it), offer(&it.put_away)),
        (None, None) => nothing(),
    };
    let writes = match &view.field {
        Some(draft) => {
            let to = Message::Chat(id.clone());
            let working = !matches!(view.button, SendOrStop::Send(_));
            let hint = match chat.gone {
                Some(_) => String::new(),
                None => says::message_hint(view.wait.as_ref(), device, working, here(mac)),
            };
            let here = pictures
                .all()
                .among(view.chips.iter().filter_map(|it| pictured(&it.view)));
            let of = id.clone();
            let mut written = message_field(("draft", id), &to, draft)
                .placeholder(hint)
                .caret_away(view.caret_away, move |away| {
                    Do::Core(Act::Composer(of.clone(), ComposerAct::CaretAway(away)).into())
                });
            let does = &view.keys;
            let own = [
                (Key::Up, &does.up),
                (Key::Down, &does.down),
                (Key::Tab, &does.tab),
                (Key::Escape, &does.escape),
            ];
            for (key, does) in own {
                // One the core has nothing for is the field's own: Tab goes
                // on to the next control.
                if *does != Offered::Hidden {
                    written = written.on(key, offer(does).ready().cloned());
                }
            }
            let written = written.on(Key::Enter, offer(&view.keys.enter).ready().cloned());
            let written = written.el(chips(&to, &view.chips, &here));
            let at = KeysTarget::Field(to.field());
            let over = [
                commands(&view.commands),
                maybe(view.comments.as_ref(), |chip| {
                    comments(chip, chat.parts.review.as_ref())
                }),
            ];
            let attach = attach(&to, called(&chat.agent.name));
            let provider = card.map_or("", |card| &card.provider);
            let runs = maybe(chat.card.as_ref(), |card| {
                let runs = &card.runs_on;
                let mut permissions = runs.permissions.iter().map(|it| &it.choice);
                let permission = permissions.find(|it| it.current);
                let turn = offer(&runs.settings);
                runs_on(provider, &runs.controls, permission, turn, picker)
            });
            let foot = [attach, space(), runs, send(&view.button, mac)];
            frame(&to, over, typed_in(written.name("Message"), at, keys), foot)
        }
        None if view.mode == Mode::Ended => {
            let agent = if agent.is_empty() {
                "its program"
            } else {
                agent
            };
            let said = format!("Ended · {agent} can’t reopen this conversation");
            words(span(said, SMALL, SECONDARY)).pad_xy(0.0, 8.0)
        }
        None if matches!(view.mode, Mode::Native { .. }) => subagent(agent, &view.stop),
        None => nothing(),
    };
    let sign_in = maybe(view.sign_in.as_ref(), |view| sign_in(view, device));
    column([notice, sign_in, waiting(chat, device), writes]).gap(8.0)
}

/// In place of the field, in the chat of a subagent that `agent` runs.
fn subagent(agent: &str, stop: &Offered<Act, Why>) -> El<Do> {
    let stop = match stop {
        Offered::Hidden => nothing(),
        Offered::Disabled(_) => words(span(STOPPING, SMALL, TERTIARY)).lines(1).stiff(),
        Offered::Ready(_) => button("Stop", Tone::Quiet, offer(stop)),
    };
    row([
        mark(icons::GIT_BRANCH, 15.0, SECONDARY).stiff(),
        column([
            words(span(says::run_by(agent), BODY.weight(MEDIUM), TEXT)),
            words(span(says::TAKES_NO_MESSAGES, SMALL, SECONDARY)),
        ])
        .gap(1.0)
        .grow(),
        stop,
    ])
    .gap(10.0)
    .pad_xy(14.0, 11.0)
    .fill(RAISED)
    .border(1.0, LINE)
    .round(PANEL)
}

/// Why something was not done, over what it was asked with, and a way to put
/// that away.
pub fn said(why: String, away: Offer<Do>) -> El<Do> {
    row([
        words(span(why, SMALL, FAILURE)).selects().grow(),
        dismiss(away).level(Align::Start),
    ])
    .gap(8.0)
    // The cross itself ends where the composer does.
    .pads([0.0, -4.5, 0.0, 0.0])
}

/// Words with code between backticks.
pub fn with_code(said: &str) -> El<Do> {
    let mut code = true;
    let spans = said.split('`').map(|part| {
        code = !code;
        let set = if code { SMALL_CODE } else { SMALL };
        span(part.to_owned(), set, SECONDARY)
    });
    rich(spans.collect::<Vec<_>>())
}

fn sign_in(view: &SignInView, device: &str) -> El<Do> {
    let (title, detail) = says::sign_in(view, device);
    row([
        mark(icons::CIRCLE_ALERT, 15.0, CAUTION)
            .pads([1.0, 0.0, 0.0, 0.0])
            .level(Align::Start),
        column([
            words(span(title, BODY.weight(MEDIUM), TEXT)),
            with_code(&detail).selects(),
        ])
        .gap(3.0)
        .grow(),
    ])
    .gap(10.0)
    .pad_xy(14.0, 11.0)
    .fill(RAISED)
    .border(1.0, LINE)
    .round(PANEL)
}

/// Messages the agent has not taken yet: those queued behind its turn, then
/// those on their way or perhaps lost.
fn waiting(chat: &ChatPane, device: &str) -> El<Do> {
    let view = &chat.composer;
    let queued = view.queue.iter().map(|one| {
        let (words, state) = says::queued(one);
        let choices = [("Send Now", &one.send_now), ("Take Back", &one.withdraw)];
        waits(words, state, false, choices)
    });
    let underway = view.underway.iter();
    let underway = underway.filter(|it| it.prompt.lands == Lands::Queue || says::is_lost(it));
    let underway = underway.map(|one| {
        let (words, state) = says::underway(one, device);
        let choices = [("Send Again", &one.resend), ("Discard", &one.discard)];
        waits(words, state, says::is_lost(one), choices)
    });
    let rows: Vec<_> = queued.chain(underway).collect();
    if rows.is_empty() {
        return nothing();
    }
    column(rows)
        .pads([4.0, 6.0, 4.0, 14.0])
        .fill(WELL)
        .round(CARD_CORNER)
        .name("Waiting messages")
}

fn waits(
    said: String,
    state: String,
    lost: bool,
    choices: [(&str, &Offered<Act, Why>); 2],
) -> El<Do> {
    let (icon, ink) = match lost {
        true => (icons::CIRCLE_ALERT, FAILURE),
        false => (icons::CLOCK, TERTIARY),
    };
    let choices = choices.map(|(name, does)| {
        let does = offer(does);
        middle(
            words(span(name.to_owned(), SMALL, SECONDARY))
                .lines(1)
                .hover_ink(TEXT),
        )
        .height(22.0)
        .pad_xy(8.0, 0.0)
        .round(TAG)
        .pressable(does)
    });
    row([
        mark(icon, 13.0, ink),
        words(span(said, BODY, TEXT)).lines(1).grow(),
        words(span(state, SMALL, TERTIARY)).lines(1).stiff(),
        row(choices).stiff(),
    ])
    .gap(8.0)
    .height(28.0)
}

/// The commands that match what is written, one of them lit for the keys.
fn commands(offered: &[CommandOffer]) -> El<Do> {
    if offered.is_empty() {
        return nothing();
    }
    let rows = offered.iter().map(|one| {
        let command = &one.command;
        let name = match command.source.as_str() {
            "" => command.name.clone(),
            source => format!("{}, from {source}", command.name),
        };
        let row = row([
            words(span(name, CODE, TEXT)).lines(1).stiff(),
            words(span(command.description.clone(), SMALL, SECONDARY)).lines(1),
        ])
        .gap(8.0)
        .height(26.0)
        .pad_xy(10.0, 0.0)
        .round(CONTROL)
        .lights()
        .role(Role::ListBoxOption)
        .on(one.lit);
        let row = if one.lit { row.fill(PRESSED) } else { row };
        row.press(offer(&one.pick))
    });
    column(rows.collect::<Vec<_>>())
        .pads([6.0, 6.0, 0.0, 6.0])
        .role(Role::ListBox)
        .name("Commands")
}

/// The review's comments, which go with the next message.
fn comments(chip: &ReviewChip, review: Option<&ReviewShown>) -> El<Do> {
    let count = count_of(chip.comments, "comment");
    let away = review.map_or(Offer::Hidden, |review| offer(&review.discard));
    row([
        row([
            mark(icons::MESSAGE_SQUARE_TEXT, 13.0, SECONDARY),
            words(span(format!("Review · {count}"), BODY, SECONDARY)).lines(1),
        ])
        .gap(5.0)
        .height(BUTTON)
        .pads([0.0, 4.0, 0.0, 8.0]),
        cross_button("Discard Drafts…", away).size(20.0, 20.0),
        space(),
    ])
    .pads([8.0, 8.0, 0.0, 8.0])
}

/// The composer's own frame, whoever the message is for: what stands over
/// the words, the words, and the controls under them.
pub fn frame(
    to: &Message,
    over: impl IntoIterator<Item = El<Do>>,
    words: El<Do>,
    foot: impl IntoIterator<Item = El<Do>>,
) -> El<Do> {
    let to = to.clone();
    let dropped = layers([])
        .border(1.0, ACCENT)
        .round(PANEL)
        .unfelt()
        .on_drag();
    let over = over.into_iter();
    // Two lines each with the room under them that a line after would have.
    let words = column([words])
        .least(0.0, 68.0)
        .pads([14.0, 16.0, 4.0, 16.0]);
    let foot = row(foot).gap(6.0).pads([0.0, 8.0, 8.0, 8.0]);
    layers([column(over.chain([words, foot])), dropped])
        .fill(RAISED)
        .border(1.0, LINE)
        .focus_border(FOCUSED)
        .round(PANEL)
        .shadow(LYING)
        .leads_to_field()
        .drops(move |clip| Do::Attach {
            to: to.clone(),
            over: None,
            clip,
        })
}

pub fn attach(to: &Message, agent: &str) -> El<Do> {
    let name = format!("Attach files for {agent}");
    let does = Offer::Ready(Do::PickFiles(to.clone()));
    icon_button(icons::PAPERCLIP, &name, "", does)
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
    field
        .lines(2, 12)
        .styled(markdown)
        .takes(move |clip, over| {
            let over = over.start as u32..over.end as u32;
            if let Some(text) = long_paste(clip) {
                let attach = MessageAct::AttachText {
                    text,
                    at: Some(over.start),
                    over: over.end - over.start,
                };
                return Some(Do::Core(taken.write(attach)));
            }
            attaches(clip).then(|| Do::Attach {
                to: taken.clone(),
                over: Some(over),
                clip: clip.clone(),
            })
        })
}

/// Files, or a picture with nothing to read. Of what is there as words too,
/// such as cells of a sheet, the words are meant.
fn attaches(clip: &Clip) -> bool {
    !clip.files.is_empty() || (clip.picture.is_some() && clip.text.is_none())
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

/// Its markdown as it will read, with every mark still there.
fn markdown(words: &str) -> Vec<Styled> {
    // Most messages have none, and cost nothing here.
    if !words.contains(['*', '_', '`', '>']) {
        return Vec::new();
    }
    let mut styled: Vec<Styled> = Vec::new();
    for ((at, letter), ink) in words.char_indices().zip(draft_inks(words)) {
        if ink == Default::default() {
            continue;
        }
        let shade = match () {
            () if ink.mark || ink.rail => TERTIARY,
            () if ink.code || ink.quote => SECONDARY,
            () => TEXT,
        };
        let set = if ink.code { CODE } else { READING };
        let set = if ink.bold { set.weight(SEMIBOLD) } else { set };
        let set = if ink.italic { set.italic() } else { set };
        let end = at + letter.len_utf8();
        match styled.last_mut() {
            Some((range, was, had)) if range.end == at && (*was, *had) == (set, shade) => {
                range.end = end;
            }
            _ => styled.push((at..end, set, shade)),
        }
    }
    styled
}

/// The files among the words, each with a cross that takes it out.
pub fn chips(to: &Message, chips: &[message::Chip], here: &Here) -> Vec<Chip<Do>> {
    let one = |chip: &message::Chip| {
        let away = Offer::Ready(Do::Core(to.write(MessageAct::TakeOut(chip.file))));
        Chip {
            id: chip.file.0.into(),
            name: chip_words(&chip.view).0,
            el: ui_parts::message::chip(&LOOK, &chip.view, chip.attaching, here, Some(away)),
        }
    };
    chips.iter().map(one).collect()
}

/// Sends, or stops the agent while it works and nothing is written.
fn send(button: &SendOrStop, mac: bool) -> El<Do> {
    let (name, keys, does) = match button {
        SendOrStop::Send(does) => ("Send", "↩", does),
        SendOrStop::Queue(does) => ("Queue", "↩", does),
        SendOrStop::Stop(does) => ("Stop", "⌘.", does),
    };
    let name_with_keys = format!("{name} ({})", keys_said(keys, mac));
    let icon = |ink| match button {
        SendOrStop::Stop(_) => layers([]).size(9.0, 9.0).round(2.0).fill(ink),
        _ => mark(icons::SEND, 14.0, ink),
    };
    round(name, name_with_keys, icon, offer(does))
}

/// The round button a composer ends with.
pub fn round(name: &str, help: String, icon: impl Fn(Shade) -> El<Do>, does: Offer<Do>) -> El<Do> {
    let (fill, ink) = match does {
        Offer::Ready(_) => (PRIMARY, ON_PRIMARY),
        _ => (UNREADY, SECONDARY),
    };
    middle(icon(ink))
        .size(BUTTON, BUTTON)
        .stiff()
        .fill(fill)
        .round(BUTTON / 2.0)
        .name(name)
        .help(help)
        .press(does)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paste_is_words_where_it_has_any_and_a_file_where_it_is_one_or_long() {
        let clip = |files: &[&str], picture: bool, text: Option<&str>| Clip {
            files: files.iter().map(Into::into).collect(),
            picture: picture.then(|| vec![0]),
            text: text.map(str::to_owned),
            own: None,
        };
        assert!(attaches(&clip(&[], true, None)), "a screenshot");
        assert!(attaches(&clip(&["a.txt"], false, Some("a.txt"))), "a file");
        assert!(!attaches(&clip(&[], true, Some("cells"))));
        assert!(!attaches(&clip(&[], false, Some("words"))));
        let long = "a line\n".repeat(8);
        assert_eq!(
            long_paste(&clip(&[], false, Some(&long))),
            Some(long.clone())
        );
        assert_eq!(long_paste(&clip(&[], false, Some("a line"))), None);
        // A file's own name, or what is in it, is not pasted with it.
        assert_eq!(long_paste(&clip(&["a.txt"], false, Some(&long))), None);
    }
}
