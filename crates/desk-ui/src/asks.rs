//! What the agent waits on, over the message being written: what it wants, in
//! full, and every answer there is to it.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use app_core::approvals::{KeyLine, KeyLineKind, KeyOther, KeyPick, KeySlot, KeyUse, KeyView};
use app_core::asks::{
    AskField, AsksAct, AsksView, FormEntry, FormFieldView, LinkView, PickOffer, QuestionOffers,
};
use app_core::kit::{ChatId, Given, KeysTarget, KeysWanted};
use app_core::secrets::SheetLine;
use app_core::{
    Act, AskBody, AskMode, CardState, ChoiceOutcome, FieldId, FormField, FormFieldKind,
    Offer as Offered, OptionView, QuestionView, Why,
};
use gui::code::code;
use gui::el::{
    Align, El, Item, Link, Offer, by_hand, column, layers, mark, maybe, nothing, rich, row, scroll,
    space, words,
};
use gui::geom::rect;
use gui::text::span;
use gui::window::accesskit::Role;
use gui::window::{Key, KeyPress, Modifiers};

use crate::controls::{
    AnswersBy, Controls, Tone, UNUSABLE, answer, aside_button, button, chip, faded, field_frame,
    small_button, spinner, typed_in,
};
use crate::fields::line_field;
use crate::forms::tick;
use crate::patch::Patches;
use crate::prose::{self, Leads, prose};
use crate::theme::*;
use crate::words::{asks as says, device, fleet, keys_said, offer, why_not};
use crate::{Do, icons, middle};

/// The tallest what an agent would do, or a plan, is before it scrolls: all
/// of it can be read before it is allowed.
const TALLEST: f32 = 280.0;
/// The tallest an option's preview is before it scrolls.
const PREVIEW: f32 = 236.0;
/// Between the card's edge and what is in it.
const EDGES: f32 = 16.0;
/// How much of that the scroll bar takes: what is left holds the ring of what
/// the keyboard scrolls, clear of the card's border.
const BAR_ROOM: f32 = 12.0;
/// Between what the keyboard scrolls and its ring, on the other sides.
const RING_ROOM: f32 = 6.0;

struct Ask<'a> {
    id: &'a ChatId,
    view: &'a AsksView,
    by: ByKey<'a>,
}

/// The keyboard as it is for an ask.
pub struct ByKey<'a> {
    pub wanted: Option<&'a KeysWanted>,
    /// The person has words in a message, whose keys the ask's are then not.
    pub writes: bool,
    /// Return and Escape answer it at some point, which its buttons say.
    pub answers: bool,
    pub mac: bool,
}

/// While the keyboard is on the message under it.
const BY_TAB: &str = "Tab to answer";

/// `stop` ends the turn, for an ask that has no answer here.
pub fn asks(
    id: &ChatId,
    view: &AsksView,
    stop: &Offered,
    by: ByKey<'_>,
    leads: &Leads,
    patches: &Patches,
) -> El<Do> {
    let (writes, keys) = (by.writes, by.wanted);
    let ask = Ask { id, view, by };
    let card = &view.card;
    let besides = maybe(view.switch.as_ref(), |switch| {
        tick(
            &says::besides(&switch.with),
            "",
            switch.on,
            offer(&switch.turn),
        )
    });
    // Its bar stands in the card's edge, beside the words and not over them.
    let content =
        column([ask.content(leads, patches)]).pads([RING_ROOM, BAR_ROOM, RING_ROOM, RING_ROOM]);
    let content = scroll("content", content)
        .fades(RAISED)
        .round(CONTROL)
        .read_by_key();
    let content = match card.body {
        AskBody::Command { .. }
        | AskBody::Tool { .. }
        | AskBody::Plan { .. }
        | AskBody::Key { .. } => content.most_height(TALLEST + 2.0 * RING_ROOM),
        _ => content,
    };
    let key = maybe(view.key.as_ref(), |key| ask.key_entered(key));
    let content = column([content])
        .pads([-RING_ROOM, -BAR_ROOM, -RING_ROOM, -RING_ROOM])
        .grow_down();
    let tab = writes && !view.takes_keys;
    let whole = column([
        ask.head(tab),
        content,
        key,
        besides,
        ask.state(),
        ask.buttons(stop),
    ])
    .gap(13.0)
    .pad(EDGES)
    .fill(RAISED)
    .border(1.0, EDGE)
    .focus_border(FOCUSED)
    .round(PANEL)
    .shadow(LYING)
    .role(Role::Group)
    .name(says::headline(&card.body));
    let whole = typed_in(
        whole.keys({
            let answers = answers_by_key(view);
            let arrows = arrows(id, view, None);
            move |press| answers(press).or_else(|| arrows(press))
        }),
        KeysTarget::Ask(id.clone()),
        keys,
    );
    let whole = match view.takes_keys {
        true => whole,
        false => whole.every_key(Act::Asks(id.clone(), AsksAct::KeyPressed).into()),
    };
    // Another ask is another card: nothing written or scrolled in this one
    // is left in it.
    column([whole.id(&card.key).grow_down()])
}

/// What answers an ask while no words are being typed.
pub fn answers_by_key(view: &AsksView) -> impl Fn(&KeyPress) -> Option<Do> + 'static {
    let enter = offer(&view.by_return).ready().cloned();
    let escape = offer(&view.by_escape).ready().cloned();
    move |press| match press.key {
        _ if press.repeat || press.modifiers != Modifiers::default() => None,
        Key::Enter => enter.clone(),
        Key::Escape => escape.clone(),
        _ => None,
    }
}

/// The arrows in a question of one answer, as among radio buttons: in this
/// one, else in the one last answered in.
fn arrows(
    id: &ChatId,
    view: &AsksView,
    question: Option<u32>,
) -> impl Fn(&KeyPress) -> Option<Do> + 'static {
    let of = id.clone();
    let ask = view.card.key.clone();
    let asks = matches!(view.card.body, AskBody::Question(_)) && view.mode == AskMode::Normal;
    move |press| {
        let back = match press.key {
            _ if !asks || press.modifiers != Modifiers::default() => return None,
            Key::Up => true,
            Key::Down => false,
            _ => return None,
        };
        let ask = ask.clone();
        let arrow = AsksAct::Arrow {
            ask,
            question,
            back,
        };
        Some(Act::Asks(of.clone(), arrow).into())
    }
}

impl Ask<'_> {
    /// `tab` says how the keyboard comes here from the message.
    fn head(&self, tab: bool) -> El<Do> {
        let card = &self.view.card;
        let (icon, ink) = match &card.body {
            AskBody::Question(_) | AskBody::Form { .. } => (icons::MESSAGE_CIRCLE_QUESTION, YOU),
            AskBody::Key { .. } => (icons::KEY, YOU),
            AskBody::SetUp { .. } => (icons::SANDBOX, TEXT),
            _ => (icons::SHIELD, YOU),
        };
        // What the card is about is in its title alone.
        let title = match &card.body {
            AskBody::Key {
                title, why: about, ..
            }
            | AskBody::SetUp { title, about, .. } => column([
                words(span(title.clone(), READING.weight(SEMIBOLD), TEXT)),
                maybe((!about.is_empty()).then_some(about), |about| {
                    words(span(about.clone(), BODY, SECONDARY)).leading(2.0)
                }),
            ])
            .gap(2.0)
            .selects()
            .grow(),
            body => words(span(says::headline(body), SMALL.weight(MEDIUM), SECONDARY)).lines(1),
        };
        let said = |said: String, ink| words(span(said, SMALL.weight(MEDIUM), ink)).lines(1);
        // Said where there is always room: an answer is there in a moment,
        // and a line of its own would make the card jump for that long.
        let sending = card.state == CardState::Sending;
        let aside = match sending {
            true => row([
                spinner("Sending"),
                said("Sending…".to_owned(), SECONDARY).stiff(),
            ])
            .gap(6.0),
            false => maybe(tab.then_some(BY_TAB), |by| {
                said(by.to_owned(), TERTIARY).stiff()
            }),
        };
        let large = matches!(card.body, AskBody::SetUp { .. } | AskBody::Key { .. });
        let icon = mark(icon, if large { 18.0 } else { 14.0 }, ink).stiff();
        let position = maybe(says::position(card), |at| said(at, TERTIARY).stiff());
        match large {
            // Beside the first of its lines.
            true => row([icon, title, aside.stiff(), position])
                .cross(Align::Start)
                .gap(11.0),
            false => row([icon, title, space(), aside.stiff(), position]).gap(8.0),
        }
    }

    fn content(&self, leads: &Leads, patches: &Patches) -> El<Do> {
        let why = |said: &str, ink| {
            maybe(Some(said).filter(|said| !said.is_empty()), |said| {
                words(span(said.to_owned(), READING, ink)).leading(6.0)
            })
        };
        let parts = match &self.view.card.body {
            AskBody::Command {
                command,
                cwd,
                reason,
                description,
            } => {
                let said = if description.is_empty() {
                    reason
                } else {
                    description
                };
                let folder = match &**cwd {
                    "" => String::new(),
                    cwd => format!("{} ❯ ", fleet::folder(cwd)),
                };
                vec![why(said, PROSE), given(&folder, command)]
            }
            AskBody::Edit {
                path,
                added,
                removed,
                reason,
                ..
            } => vec![
                why(reason, SECONDARY),
                file(path, Some(*added), Some(*removed)),
                patches.shown(&Rc::new(LOOK.clone())),
            ],
            AskBody::SetUp {
                summary,
                path,
                patch,
                added,
                removed,
                adds,
                warning,
                ..
            } => {
                let some = |count: u32| Some(count).filter(|count| *count > 0);
                let named = maybe((!path.is_empty()).then_some(path), |path| {
                    file(path, some(*added), some(*removed))
                });
                let warning = maybe((!warning.is_empty()).then_some(warning), |warning| {
                    row([
                        mark(icons::CIRCLE_ALERT, 14.0, CAUTION).stiff(),
                        prose::line(&LOOK, warning, SMALL, CAUTION)
                            .leading(4.0)
                            .grow(),
                    ])
                    .gap(10.0)
                    .cross(Align::Start)
                });
                let rows = adds.iter().map(|file| {
                    let said = column([
                        words(span(file.path.clone(), SMALL_CODE, TEXT)),
                        prose::line(&LOOK, &file.said, SMALL, SECONDARY),
                    ]);
                    row([mark(icons::FILE_TEXT, 14.0, SECONDARY).stiff(), said.grow()]).gap(10.0)
                });
                vec![
                    maybe((!summary.is_empty()).then_some(summary), |said| {
                        words(span(said.clone(), BODY, PROSE)).leading(4.0)
                    }),
                    maybe((!adds.is_empty()).then_some(rows), |rows| {
                        column(rows.collect::<Vec<_>>()).gap(10.0)
                    }),
                    maybe((!patch.is_empty()).then_some(named), |named| {
                        column([named, patches.shown(&Rc::new(LOOK.clone()))]).gap(8.0)
                    }),
                    warning,
                ]
            }
            AskBody::Tool { arguments, .. } if arguments.is_empty() => Vec::new(),
            AskBody::Tool { arguments, .. } => vec![given("", arguments)],
            AskBody::Question(all) => {
                let offers = self.view.questions.iter().flat_map(|it| &it.each);
                let each = (0..).zip(all.iter().zip(offers));
                each.map(|(at, (question, offers))| self.question(at, question, offers, leads))
                    .collect()
            }
            AskBody::Plan { title, body } => {
                let title = maybe(title.clone(), |title| {
                    words(span(title, READING.weight(SEMIBOLD), TEXT))
                });
                let plan = column([title, prose(&LOOK, &body.blocks, leads)]).gap(8.0);
                vec![plan]
            }
            AskBody::Form {
                message, fields, ..
            } => {
                let shown = (0..).zip(fields.iter().zip(&self.view.form));
                let shown = shown.map(|(at, (field, view))| self.field(at, field, view));
                vec![why(message, SECONDARY), column(shown).gap(8.0)]
            }
            AskBody::Link { message, url, .. } => {
                let link = self.view.link.as_ref();
                vec![
                    why(message, SECONDARY),
                    maybe(link, |link| address(url, link)),
                ]
            }
            AskBody::Access {
                reason,
                read,
                write,
                network,
                hosts,
            } => {
                let list = |did: &str, what: &[String]| match what {
                    [] => None,
                    what => Some(format!("{did} {}", what.join(", "))),
                };
                let network = network.then(|| match &hosts[..] {
                    [] => "Network".to_owned(),
                    hosts => format!("Network to {}", hosts.join(", ")),
                });
                let lines = [list("Read", read), list("Write", write), network];
                let lines = lines.into_iter().flatten();
                let lines = lines.map(|line| words(span(line, SMALL_CODE, PROSE)));
                vec![why(reason, SECONDARY), column(lines).gap(2.0)]
            }
            AskBody::Key { .. } => vec![maybe(self.view.key.as_ref(), key_lines)],
            AskBody::Unknown => vec![why(says::UNKNOWN, SECONDARY)],
        };
        column(parts).gap(12.0).selects()
    }

    /// Which key it is to be, or where one is pasted, and what is kept of it.
    fn key_entered(&self, key: &KeyView) -> El<Do> {
        let warned = |said: El<Do>| {
            row([
                column([mark(icons::CIRCLE_ALERT, 14.0, CAUTION)])
                    .pads([1.0, 0.0, 0.0, 0.0])
                    .stiff(),
                said.leading(4.0).selects().grow(),
            ])
            .gap(10.0)
            .cross(Align::Start)
        };
        let warning = maybe(key.warning.as_ref(), |warning| {
            warned(words(span(warning.clone(), SMALL, CAUTION)))
        });
        let script = maybe(key.script.as_ref(), |it| {
            let ink = if it.warns { CAUTION } else { SECONDARY };
            let said = span(format!("{} ", it.said), SMALL, ink);
            let more = span(it.label.clone(), SMALL, ink).under(QUATERNARY).link(0);
            let said = rich([said, more]).links([Link {
                press: offer(&it.open),
                help: String::new(),
                menu: Vec::new(),
            }]);
            match it.warns {
                true => warned(said),
                false => said.leading(4.0).selects(),
            }
        });
        let slots = key.slots.iter();
        // What stands at the foot of the card is not here too.
        let slots = slots.filter(|slot| !is_bare(slot)).map(|slot| {
            let other = slot.other.as_ref().filter(|_| other_key(key).is_none());
            self.key_slot(slot, other)
        });
        let slots: Vec<_> = slots.collect();
        let slots = maybe((!slots.is_empty()).then_some(slots), |slots| {
            column(slots).gap(12.0)
        });
        let tick = maybe(key.tick.as_ref(), |it| {
            tick(&it.label, "", it.on, offer(&it.turn))
        });
        let all: Vec<_> = [warning, script, slots, tick]
            .into_iter()
            .filter(|one| !one.is_nothing())
            .collect();
        maybe((!all.is_empty()).then_some(all), |all| {
            column(all).gap(14.0)
        })
    }

    fn key_slot(&self, slot: &KeySlot, other: Option<&KeyOther>) -> El<Do> {
        let named = maybe((!slot.name.is_empty()).then_some(&slot.name), |name| {
            words(span(name.clone(), SMALL.weight(MEDIUM), TEXT))
        });
        let picks = slot.picks.iter().map(key_pick);
        let picks: Vec<_> = picks.collect();
        let picks = maybe((!picks.is_empty()).then_some(picks), |picks| {
            column(picks).gap(6.0)
        });
        let labelled = slot.lines.len() > 1;
        let lines = slot
            .lines
            .iter()
            .map(|it| self.key_field(slot.at, it, labelled));
        let other = maybe(other, |other| small(&other.label, &other.turn));
        column([named, picks].into_iter().chain(lines).chain([other])).gap(8.0)
    }

    /// A line of a key that is pasted, `labelled` where it isn't the only one.
    fn key_field(&self, slot: u32, it: &SheetLine, labelled: bool) -> El<Do> {
        let label = maybe(labelled.then_some(&it.label), |label| {
            words(span(label.clone(), SMALL.weight(MEDIUM), TEXT)).unsaid()
        });
        let which = AskField::Key(slot, it.line);
        let field = self.written_as(which, &it.given, [&it.empty, &it.label], it.hidden, None);
        let note = maybe(it.note.as_ref(), |note| {
            words(span(note.clone(), SMALL, SECONDARY))
        });
        column([label, field, note]).gap(5.0)
    }

    fn question(
        &self,
        at: u32,
        question: &QuestionView,
        offers: &QuestionOffers,
        leads: &Leads,
    ) -> El<Do> {
        let picked = offers.options.iter().position(|it| it.picked);
        let stop = picked.unwrap_or(0) as u32;
        let options = (0..).zip(question.options.iter().zip(&offers.options));
        let options = options.map(|(nth, (option, pick))| {
            let preview = offers.preview == Some(nth) && !option.preview.is_empty();
            let chosen = choice(question.multi_select, option, pick);
            let sends = self.view.questions.as_ref().map(|all| offer(&all.send));
            let sends = sends.filter(|_| pick.picked && !question.multi_select);
            let arrows = arrows(self.id, self.view, Some(at));
            let chosen = chosen.passed_by(!question.multi_select && nth != stop);
            let chosen = chosen.keys(move |press| match press.key {
                // Picked already, it is the answer to send.
                Key::Enter if !press.repeat && press.modifiers == Modifiers::default() => {
                    sends.as_ref()?.ready().cloned()
                }
                _ => arrows(press),
            });
            column([
                chosen,
                maybe(preview.then_some(&option.preview), |preview| {
                    drawing(("preview", at, nth), preview)
                }),
            ])
            .gap(6.0)
        });
        let other = match &offers.other {
            Some(given) => {
                let which = AskField::Other(at);
                self.written(which, given, "Something else", question.secret, None)
            }
            None => small("Something else…", &offers.something_else),
        };
        let note = match &offers.note {
            Some(given) => {
                let which = AskField::QuestionNote(at);
                self.written(which, given, "Add a note", false, None)
            }
            None => small("Add a Note", &offers.add_note),
        };
        column([
            prose::asked(&LOOK, &question.question_runs, leads),
            column(options).gap(10.0),
            other,
            note,
        ])
        .gap(14.0)
    }

    /// A field of one line on the ask. `enter` is what Return in it does,
    /// where that is not what it does on the whole of the ask.
    fn written(
        &self,
        which: AskField,
        given: &Given,
        hint: &str,
        secret: bool,
        enter: Option<&Offered>,
    ) -> El<Do> {
        self.written_as(which, given, [hint, hint], secret, enter)
    }

    /// The same where what it is called is more than its `hint` says.
    fn written_as(
        &self,
        which: AskField,
        given: &Given,
        [hint, name]: [&str; 2],
        secret: bool,
        enter: Option<&Offered>,
    ) -> El<Do> {
        // Words written now would be in no answer: one is on its way without
        // them, or is sent again as it was.
        let shut = match &self.view.card.state {
            CardState::Sending => Some(Why::Working),
            CardState::NotConfirmed => Some(Why::NotConfirmed),
            _ => None,
        };
        if let Some(why) = shut {
            return shut_field(given, hint, secret, why_not(&why));
        }
        let (id, ask) = (self.id.clone(), self.view.card.key.clone());
        let at = FieldId::Ask(id.clone(), ask.clone(), which);
        let mut field = line_field(&at, given, READING, move |edit| {
            let ask = ask.clone();
            Act::Asks(
                id.clone(),
                AsksAct::Typed {
                    ask,
                    field: which,
                    edit,
                },
            )
        })
        .placeholder(hint);
        if secret {
            field = field.secret();
        }
        if let Some(enter) = enter {
            field = field.on(Key::Enter, offer(enter).ready().cloned());
        }
        let field = typed_in(
            field.el([]).name(name),
            KeysTarget::Field(at),
            self.by.wanted,
        );
        let field = layers([field.level(Align::Middle)]);
        field_frame(field.pad_xy(7.0, 0.0).height(28.0))
    }

    fn field(&self, at: u32, field: &FormField, view: &FormFieldView) -> El<Do> {
        let named = match field.required {
            true => format!("{} *", field.title),
            false => field.title.clone(),
        };
        let names: &[String] = match &field.kind {
            FormFieldKind::Choice { options } | FormFieldKind::Many { options, .. } => options,
            _ => &[],
        };
        let over = |named: String| words(span(named, SMALL, SECONDARY)).lines(1);
        let mut parts = match &view.entry {
            FormEntry::Toggle { on, turn } => vec![tick(&named, "", *on, offer(turn))],
            FormEntry::OneOf { options, none } => {
                let item = |name: &str, ticked, does: &Offered| {
                    Item::new(name, offer(does)).ticked(ticked)
                };
                let all = || names.iter().zip(options);
                let picked = all().find(|(_, option)| option.picked);
                let shown = picked.map_or("Choose", |(name, _)| name);
                let mut items = vec![item("Choose", picked.is_none(), none)];
                items.extend(all().map(|(name, it)| item(name, it.picked, &it.pick)));
                let said = format!("{named}: {shown}");
                let shown = chip(None, shown, true).fill(QUIET).name(said);
                vec![
                    row([
                        words(span(named.clone(), BODY, TEXT)).lines(1),
                        shown.menu(items).stiff(),
                    ])
                    .gap(8.0),
                ]
            }
            FormEntry::AnyOf { options } => {
                let each = names.iter().zip(options);
                let each = each.map(|(name, it)| tick(name, "", it.picked, offer(&it.pick)));
                [over(named)].into_iter().chain(each).collect()
            }
            FormEntry::Text(given) => {
                let which = AskField::Form(at);
                let written = self.written(which, given, &field.title, false, None);
                vec![over(named), written]
            }
        };
        parts.extend(
            view.problem
                .as_ref()
                .map(|problem| words(span(says::problem(problem), CAPTION, FAILURE))),
        );
        column(parts).gap(4.0)
    }

    /// What became of the answer that was given.
    fn state(&self) -> El<Do> {
        let said = |said: String, ink| words(span(said, SMALL, ink));
        match &self.view.card.state {
            CardState::Open | CardState::Dismissed | CardState::Sending => nothing(),
            CardState::Rejected(refusal) => {
                let why = refusal.detail.clone();
                said(
                    why.unwrap_or_else(|| says::NOT_ACCEPTED.to_owned()),
                    FAILURE,
                )
            }
            CardState::NotConfirmed => row([
                said(says::NOT_CONFIRMED.to_owned(), CAUTION),
                space(),
                small("Discard", &self.view.discard),
                small_button("Send Again", Tone::Primary, offer(&self.view.resend)),
            ])
            .gap(8.0),
        }
    }

    /// An answer as its button has it: one that asks for a note first says
    /// that there is more to come.
    fn named(&self, outcome: &ChoiceOutcome) -> String {
        let mut choices = self.view.card.choices.iter();
        let choice = choices.find(|choice| choice.outcome == *outcome);
        // These two are said as briefly as can be.
        let brief = matches!(outcome, ChoiceOutcome::AllowOnce | ChoiceOutcome::Deny);
        let more = !brief && choice.is_some_and(|choice| choice.takes_note);
        let said = says::answer(outcome);
        if more { format!("{said}…") } else { said }
    }

    fn buttons(&self, stop: &Offered) -> El<Do> {
        let view = self.view;
        // A key's sign is there before the key works, which is a moment after
        // the ask came, or once no message is being written: no button moves
        // away from under the pointer.
        let shown = |by: &Offered, key: &str| match self.by.answers {
            true => AnswersBy {
                key: keys_said(key, self.by.mac),
                works: *by != Offered::Hidden,
            },
            false => AnswersBy::default(),
        };
        let enter = shown(&view.by_return, "⏎");
        let none = AnswersBy::default();
        let quiet = |name: &str, does| answer(name, &none, Tone::Quiet, offer(does));
        let first = |name: &str, does| answer(name, &enter, Tone::Primary, offer(does));
        match view.mode {
            AskMode::ReplyInstead => {
                let Some(reply) = &view.replying else {
                    return nothing();
                };
                let hint = "Reply in your own words";
                let written = self.written(
                    AskField::Reply,
                    &reply.field,
                    hint,
                    false,
                    Some(&reply.send),
                );
                let give = [quiet("Cancel", &view.back), first("Reply", &reply.send)];
                answers(written, true, give)
            }
            AskMode::DenyNote => {
                let Some(note) = &view.note else {
                    return nothing();
                };
                let hint = match note.required {
                    true => "What should change",
                    false => "Say why (optional)",
                };
                let send = &note.send;
                let written = note.field.as_ref().map(|given| {
                    let send = Some(&send.press);
                    self.written(AskField::Note, given, hint, false, send)
                });
                let writes = written.is_some();
                let mut kids = vec![quiet("Cancel", &view.back)];
                let others = note.others.iter();
                kids.extend(others.map(|it| quiet(&says::answer(&it.outcome), &it.press)));
                kids.push(first(&says::answer(&send.outcome), &send.press));
                answers(written.unwrap_or_else(nothing), writes, kids)
            }
            AskMode::Normal => {
                let mut kids = Vec::new();
                if view.card.body == AskBody::Unknown {
                    kids.push(button("Stop", Tone::Primary, offer(stop)));
                } else if let Some(all) = &view.questions {
                    kids.push(quiet("Skip", &all.skip_all));
                    kids.push(first("Answer", &all.send));
                } else {
                    let escape = shown(&view.by_escape, "Esc");
                    for (at, no) in view.refusals.iter().enumerate() {
                        let key = if at == 0 { &escape } else { &none };
                        let name = self.named(&no.outcome);
                        kids.push(answer(&name, key, Tone::Quiet, offer(&no.press)));
                    }
                    let others = view.others.iter();
                    match &view.main {
                        Some(main) if view.others.is_empty() => {
                            kids.push(first(&self.named(&main.outcome), &main.press));
                        }
                        Some(main) => {
                            let main = first(&self.named(&main.outcome), &main.press);
                            kids.push(self.with_others(main));
                        }
                        None => {
                            kids.extend(others.map(|it| quiet(&self.named(&it.outcome), &it.press)))
                        }
                    }
                }
                let others = view.key.as_ref().and_then(other_key);
                let others = others
                    .into_iter()
                    .map(|it| aside_button(&it.label, offer(&it.turn)));
                let reply = aside_button("Reply Instead", offer(&view.reply));
                let aside: Vec<_> = [reply]
                    .into_iter()
                    .chain(others)
                    .filter(|one| !one.is_nothing())
                    .collect();
                let aside = maybe((!aside.is_empty()).then_some(aside), |aside| {
                    row(aside).gap(10.0)
                });
                answers(aside, false, kids)
            }
        }
    }

    /// The expected answer, with the others behind the arrow at its end.
    fn with_others(&self, main: El<Do>) -> El<Do> {
        let items = self
            .view
            .others
            .iter()
            .map(|it| Item::new(self.named(&it.outcome), offer(&it.press)));
        let any = self.view.others.iter().any(|it| it.press.ready().is_some());
        row([
            main.rounds([CONTROL, 0.0, 0.0, CONTROL]),
            middle(mark(icons::CHEVRON_DOWN, 12.0, ON_PRIMARY))
                .width(26.0)
                .least(0.0, BUTTON)
                .fill(PRIMARY)
                .hover(PRIMARY.alpha(217, 217))
                .rounds([0.0, CONTROL, CONTROL, 0.0])
                .fade(if any { 1.0 } else { UNUSABLE })
                .name("More options")
                .help("More options")
                .menu(items.collect()),
        ])
        .gap(1.0)
        .cross(Align::Stretch)
    }
}

/// What the person can say to the ask: `first` at the left, which is `written`
/// in or pressed, and the answers at the right, the expected one last. In a
/// narrow card they go on below, and none is cut.
fn answers(first: El<Do>, written: bool, given: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    const GAP: f32 = 8.0;
    /// The least a field is worth writing in beside its buttons.
    const WRITES: f32 = 160.0;
    let given = given.into_iter().filter(|one| !one.is_nothing());
    let alone = first.is_nothing();
    let kids: Vec<_> = (!alone).then_some(first).into_iter().chain(given).collect();
    let from = usize::from(!alone);
    by_hand(kids, move |room| {
        let whole = room.width;
        let wide: Vec<f32> = (0..room.count())
            .map(|one| room.natural(one).min(whole))
            .collect();
        let answers: f32 = wide[from..].iter().map(|wide| wide + GAP).sum();
        let least = match (alone, written) {
            (true, _) => 0.0,
            (_, true) => WRITES,
            _ => wide[0],
        };
        let one_line = least + answers <= whole + if alone { GAP } else { 0.0 };
        let mut lines: Vec<Vec<usize>> = Vec::new();
        let mut left = 0.0;
        for (one, wide) in wide.iter().enumerate().skip(from) {
            if lines.is_empty() || *wide > left {
                lines.push(Vec::new());
                left = whole;
            }
            left -= wide + GAP;
            lines.last_mut().expect("just begun").push(one);
        }
        if lines.is_empty() {
            lines.push(Vec::new());
        }
        let mut y = 0.0;
        if !alone && !one_line {
            let wide = if written { whole } else { wide[0] };
            let tall = room.height_at(0, wide);
            room.put(0, rect(0.0, 0.0, wide, tall));
            y = tall + GAP;
        }
        for line in lines {
            let talls = line.iter().map(|one| room.height_at(*one, wide[*one]));
            let talls: Vec<f32> = talls.collect();
            let tall = talls.iter().copied().fold(0.0, f32::max);
            let mut x = whole - line.iter().map(|one| wide[*one] + GAP).sum::<f32>() + GAP;
            if !alone && one_line {
                let wide = if written { x - GAP } else { wide[0] };
                let own = room.height_at(0, wide);
                room.put(0, rect(0.0, y + (tall - own) / 2.0, wide, own));
            }
            for (one, own) in line.into_iter().zip(talls) {
                room.put(one, rect(x, y + (tall - own) / 2.0, wide[one], own));
                x += wide[one] + GAP;
            }
            y += tall + GAP;
        }
        (y - GAP).max(0.0)
    })
}

/// A file an ask is about, and how many lines of it change.
fn file(path: &str, added: Option<u32>, removed: Option<u32>) -> El<Do> {
    let count = |sign: &str, count: Option<u32>, ink| {
        maybe(count, |count| {
            let said = format!("{sign}{count}");
            words(span(said, SMALL.even_digits(), ink)).lines(1).stiff()
        })
    };
    row([
        words(span(path.to_owned(), SMALL_CODE, PROSE)),
        count("+", added, ADDED),
        count("−", removed, REMOVED),
    ])
    .gap(6.0)
}

fn small(name: &str, does: &Offered) -> El<Do> {
    small_button(name, Tone::Quiet, offer(does)).side(Align::Start)
}

/// One of a question's options: all of it is pressed.
/// A field that takes no words now, with those in it.
fn shut_field(given: &Given, hint: &str, secret: bool, why: &str) -> El<Do> {
    let written = &given.words.text;
    let (said, ink) = match written.is_empty() {
        true => (hint.to_owned(), SECONDARY),
        false if secret => ("•".repeat(written.chars().count()), TEXT),
        false => (written.clone(), TEXT),
    };
    let name = match written.is_empty() || secret {
        true => hint.to_owned(),
        false => format!("{hint}: {written}"),
    };
    let said = words(span(said, READING, ink)).lines(1);
    let said = layers([said.level(Align::Middle)]);
    field_frame(said.pad_xy(7.0, 0.0).height(28.0))
        .fade(UNUSABLE)
        .aside()
        .role(Role::TextInput)
        .name(name)
        .help(why)
        .press(Offer::Off(why.to_owned()))
}

fn choice(many: bool, option: &OptionView, offers: &PickOffer) -> El<Do> {
    let (icon, role) = match (many, offers.picked) {
        (true, true) => (icons::SQUARE_CHECK, Role::CheckBox),
        (true, false) => (icons::SQUARE, Role::CheckBox),
        (false, true) => (icons::CIRCLE_DOT, Role::RadioButton),
        (false, false) => (icons::CIRCLE, Role::RadioButton),
    };
    let ink = if offers.picked { ACCENT } else { SECONDARY };
    let does = offer(&offers.pick);
    let why = match &does {
        Offer::Off(why) => why.clone(),
        _ => String::new(),
    };
    let more = maybe((!option.description.is_empty()).then_some(option), |it| {
        prose::line(&LOOK, &it.description_runs, BODY, SECONDARY).leading(2.0)
    });
    row([
        column([mark(icon, 14.0, ink)])
            .pads([3.0, 0.0, 0.0, 0.0])
            .stiff(),
        column([
            prose::line(&LOOK, &option.label_runs, ROW, TEXT).leading(2.0),
            more,
        ])
        .gap(3.0)
        .grow(),
    ])
    .gap(8.0)
    .cross(Align::Start)
    .round(CONTROL)
    .lights()
    .fade(faded(&does))
    .aside()
    .role(role)
    .on(offers.picked)
    .name(option.label.clone())
    .help(why)
    .press(does)
}

/// What there is to know of a key before it is allowed, each beside its label.
fn key_lines(key: &KeyView) -> El<Do> {
    const LABEL: f32 = 104.0;
    column(key.lines.iter().map(|it| {
        row([
            words(span(it.label.clone(), BODY, SECONDARY))
                .width(LABEL)
                .stiff(),
            key_line(it).grow(),
        ])
        .cross(Align::Start)
    }))
    .gap(6.0)
}

/// Its key is chosen, and nothing of it is left to show in the card.
fn is_bare(slot: &KeySlot) -> bool {
    slot.picks.is_empty() && slot.lines.is_empty() && slot.name.is_empty()
}

/// The way to another key than the one asked about, which stands with the
/// other ways on. Of several keys each has its own under it.
fn other_key(key: &KeyView) -> Option<&KeyOther> {
    match &key.slots[..] {
        [only] => only.other.as_ref(),
        _ => None,
    }
}

fn key_line(it: &KeyLine) -> El<Do> {
    let (set, ink) = match it.kind {
        KeyLineKind::Words => (BODY, TEXT),
        KeyLineKind::Good => (BODY.weight(SEMIBOLD), GOOD),
        KeyLineKind::Code => (SMALL_CODE, TEXT),
    };
    let said = words(span(it.said.clone(), set, ink));
    let aside = maybe((!it.aside.is_empty()).then_some(&it.aside), |aside| {
        words(span(aside.clone(), SMALL, SECONDARY))
    });
    let said = match it.open {
        Offered::Hidden => said,
        _ => row([
            words(span(it.said.clone(), set, ink)).lines(1),
            mark(icons::EXTERNAL_LINK, 12.0, SECONDARY).stiff(),
        ])
        .gap(5.0)
        .side(Align::Start)
        .round(4.0)
        .name(format!("Open {}", it.said))
        .press(offer(&it.open)),
    };
    let sent = maybe((!it.sent.is_empty()).then_some(&it.sent), |sent| {
        given("", sent)
    });
    column([said, aside, sent]).gap(3.0)
}

fn key_pick(it: &KeyPick) -> El<Do> {
    let (icon, ink) = match it.picked {
        true => (icons::CIRCLE_DOT, ACCENT),
        false => (icons::CIRCLE, SECONDARY),
    };
    let does = offer(&it.pick);
    row([
        column([mark(icon, 14.0, ink)])
            .pads([2.0, 0.0, 0.0, 0.0])
            .stiff(),
        column([
            words(span(it.name.clone(), BODY.weight(MEDIUM), TEXT)),
            words(span(it.about.clone(), SMALL, SECONDARY)),
        ])
        .gap(2.0)
        .grow(),
    ])
    .gap(9.0)
    .cross(Align::Start)
    .pad_xy(10.0, 8.0)
    .fill(INSET)
    .border(1.0, LINE)
    .round(CONTROL)
    .fade(faded(&does))
    .role(Role::RadioButton)
    .on(it.picked)
    .name(format!("{}, {}", it.name, it.about))
    .press(does)
}

/// What the agent uses of the person's keys just now, over the message.
pub fn keys_in_use(it: &KeyUse) -> El<Do> {
    let line = |said: String, busy: bool, stop: El<Do>| {
        let sign = match busy {
            true => spinner("Sending"),
            false => mark(icons::KEY, 14.0, SECONDARY),
        };
        row([
            sign.stiff(),
            words(span(said, SMALL, if busy { SECONDARY } else { TEXT }))
                .lines(1)
                .grow(),
            stop,
        ])
        .gap(9.0)
        .least(0.0, 24.0)
    };
    let doing = it.doing.iter();
    let doing = doing.map(|said| line(format!("Sending {said}"), true, nothing()));
    let reading = it.reading.iter().map(|said| {
        let stop = small_button("Stop", Tone::Quiet, offer(&it.stop));
        line(said.clone(), false, stop.stiff())
    });
    column(doing.chain(reading))
        .gap(4.0)
        .pads([6.0, 8.0, 6.0, 12.0])
        .fill(RAISED)
        .border(1.0, LINE)
        .round(CARD_CORNER)
        .name("Keys in use")
}

/// What the agent would run, or give a tool, after the folder it is for.
/// Nothing of it is out of sight to the side: a line too long goes on under
/// itself, whatever it is made of.
fn given(folder: &str, text: &str) -> El<Do> {
    let before: Range<usize> = 0..folder.len();
    let shown = code(format!("{folder}{text}"), CODE, PROSE)
        .inked(Arc::new(vec![(before, TERTIARY)]))
        .leading(3.0)
        .wraps()
        .el("given");
    inset(shown.pad_xy(12.0, 10.0))
}

/// What an option comes to, whose lines may be a drawing and are kept as they
/// are.
fn drawing(key: impl std::hash::Hash, text: &str) -> El<Do> {
    let shown = code(text, CODE, PROSE)
        .leading(3.0)
        .fades(INSET)
        .el("lines");
    let shown = scroll(key, shown.pad_xy(12.0, 10.0));
    inset(shown.most_height(PREVIEW).fades(INSET))
}

fn inset(shown: El<Do>) -> El<Do> {
    layers([shown])
        .fill(INSET)
        .border(1.0, LINE)
        .round(CONTROL)
        .clip()
}

/// Where a link leads, and the way there.
fn address(url: &str, link: &LinkView) -> El<Do> {
    let opens = if link.opened {
        "Open Again"
    } else {
        "Open Link"
    };
    let only = maybe(link.only_on.as_ref(), |named| {
        let said = format!("It opens only in a browser on {}.", device(named));
        words(span(said, SMALL, SECONDARY))
    });
    column([
        row([
            words(span(url.to_owned(), SMALL, SECONDARY)).grow(),
            small(opens, &link.open),
        ])
        .gap(8.0),
        only,
    ])
    .gap(16.0)
}

#[cfg(test)]
mod tests;
