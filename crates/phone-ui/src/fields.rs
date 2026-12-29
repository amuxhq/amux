//! The fields on a page, which the system draws where the page leaves them
//! room.

use std::hash::{DefaultHasher, Hash, Hasher};

use app_core::asks::{AskField, AsksView};
use app_core::composer::SendOrStop;
use app_core::kit::{ChatId, Given};
use app_core::secrets::SecretLine;
use app_core::{AskBody, CardState, ChatPane, FieldId, FormFieldKind};
use app_phone::PhoneScreen;
use ui_parts::said::{Now, when};
use ui_parts::writing::message_hint;
use ui_state::Composer as Mode;

use crate::HERE;
use crate::asks::{REPLY, note_wanted};
use crate::composer::device;

/// A field the system draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    /// The number of the place it has on the page.
    pub number: u64,
    pub field: FieldId,
    /// What is written in it.
    pub given: Given,
    /// What it says while nothing is written in it.
    pub hint: String,
    /// What a screen reader calls it.
    pub called: String,
    /// What is written is not shown.
    pub secret: bool,
    /// The keys in it are dots, but on the line the person is on.
    pub hides_keys: bool,
    /// It takes a number.
    pub number_wanted: bool,
}

impl Written {
    /// One that is plain words.
    pub fn new(field: FieldId, given: Given, hint: &str) -> Self {
        Self {
            number: number(&field),
            field,
            given,
            hint: hint.to_owned(),
            called: hint.to_owned(),
            secret: false,
            hides_keys: false,
            number_wanted: false,
        }
    }

    /// Where its hint is not what to call it.
    pub fn called(self, called: &str) -> Self {
        let called = called.to_owned();
        Self { called, ..self }
    }
}

/// Something else of the app's that a page has a place for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Hosts {
    /// It has the keyboard for this view of a terminal beside a chat, and
    /// gives the core what is typed. Nothing of it shows.
    Keys(ChatId, u64),
    /// The web page beside a chat of this id.
    Web(ChatId, u64),
}

impl Hosts {
    /// The number of its place, which no field has.
    pub fn number(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        ("hosts", self).hash(&mut hasher);
        hasher.finish()
    }
}

/// The number of the place a chat's page keeps over its foot for the edge its
/// overview is pulled in by, which no field has. The app reads where it is: the
/// edge goes with the card, and nothing of it stands in the page.
pub const OVERVIEW_TAB: u64 = 1;

/// The number of a field's place, which is the same for as long as the app
/// runs.
pub fn number(field: &FieldId) -> u64 {
    let mut hasher = DefaultHasher::new();
    field.hash(&mut hasher);
    hasher.finish()
}

/// Every field on a chat's page.
pub fn written(screen: &PhoneScreen, id: &ChatId, now: &Now) -> Vec<Written> {
    let Some(chat) = screen.chats.get(id) else {
        return Vec::new();
    };
    let asks = chat.asks.as_ref();
    let Some(asks) = asks.filter(|asks| asks.card.state != CardState::Dismissed) else {
        let field = chat.composer.field.as_ref();
        let message = field.map(|given| {
            let field = FieldId::Message(id.clone());
            Written::new(field, given.clone(), &hint(chat, now))
        });
        return message.into_iter().collect();
    };
    asked(id, asks)
}

/// Every field on what is asked.
pub fn asked(id: &ChatId, asks: &AsksView) -> Vec<Written> {
    let one = |field, given, hint: String| Written::new(field, given, &hint);
    let card = &asks.card;
    let fields = asks.fields().into_iter().map(|(which, given)| {
        let field = FieldId::Ask(id.clone(), card.key.clone(), which);
        match (which, &card.body) {
            (AskField::Other(at), AskBody::Question(all)) => Written {
                secret: all[at as usize].secret,
                ..one(field, given, "Something else".to_owned())
            },
            (AskField::Form(at), AskBody::Form { fields, .. }) => {
                let asked = &fields[at as usize];
                Written {
                    number_wanted: matches!(asked.kind, FormFieldKind::Number { .. }),
                    ..one(field, given, asked.title.clone())
                }
            }
            (AskField::QuestionNote(_), _) => one(field, given, "A note on this answer".to_owned()),
            (AskField::Key(at, line), _) => {
                let slots = asks.key.iter().flat_map(|key| &key.slots);
                let slot = slots.into_iter().find(|slot| slot.at == at);
                let lines = slot.iter().flat_map(|slot| &slot.lines);
                let it = lines.into_iter().find(|it| it.line == line);
                let hint = it.map_or("", |it| &*it.empty);
                let of = slot.map_or("", |slot| &*slot.name);
                let called = it.map_or("", |it| &*it.label);
                Written {
                    secret: line == SecretLine::Key,
                    ..one(field, given, hint.to_owned()).called(format!("{of} {called}").trim())
                }
            }
            (AskField::Reply, _) => one(field, given, String::new()).called(REPLY),
            _ => {
                let required = asks.note.as_ref().is_some_and(|note| note.required);
                one(field, given, String::new()).called(note_wanted(required))
            }
        }
    });
    fields.collect()
}

fn hint(chat: &ChatPane, now: &Now) -> String {
    let view = &chat.composer;
    if let (None, Mode::Send, Some(limit)) = (&view.wait, &view.mode, &view.limit) {
        let at = limit.resets_at_ms;
        let at = at.map(|at| format!(" · resets {}", when(at, now)));
        return format!("Usage limit reached{}", at.unwrap_or_default());
    }
    let working = !matches!(view.button, SendOrStop::Send(_));
    message_hint(view.wait.as_ref(), device(chat), working, HERE)
}
