//! Who should have the keyboard, and who has it.
//!
//! The two are kept apart. Who should is decided here, each time as a
//! numbered request, so the platform carries out each one once, when what it
//! names is on screen. Who has it is the platform's to say, as a fact. A
//! person who clicks or tabs somewhere while a request waits has said where
//! they want the keys, so the request goes.

use super::ChatId;
use crate::act::FieldId;

/// Something that can have the keyboard.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum KeysTarget {
    Field(FieldId),
    /// The list of agents, for its arrows, Return and Escape.
    Agents,
    /// The question a chat's agent asks, for its own keys.
    Ask(ChatId),
    /// The lines of a chat's review, for the arrows, and for what is typed on
    /// those picked.
    Review(ChatId),
    /// A terminal, by its number.
    Terminal(ChatId, u64),
    /// The address field of a page, by its number.
    Address(ChatId, u64),
    /// The page itself, by its number.
    Page(ChatId, u64),
    /// Something of the platform's own that is typed in: a web page, or a
    /// field the core does not hold.
    Other,
}

/// What should take the keyboard, once it is on screen.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct KeysWanted {
    /// Moves with each request, so the same target can be asked for again.
    pub asked: u64,
    pub target: KeysTarget,
}

#[derive(Debug, Default)]
pub struct Keyboard {
    asked: u64,
    want: Option<KeysTarget>,
    at: Option<KeysTarget>,
    /// Moves each time the person puts the keys somewhere themselves.
    moved: u64,
}

impl Keyboard {
    /// What has the keyboard, as the platform last said.
    pub fn at(&self) -> Option<&KeysTarget> {
        self.at.as_ref()
    }

    /// The request still waiting to be carried out.
    pub fn wanted(&self) -> Option<KeysWanted> {
        let target = self.want.clone()?;
        Some(KeysWanted {
            asked: self.asked,
            target,
        })
    }

    pub fn moved(&self) -> u64 {
        self.moved
    }

    pub(super) fn ask(&mut self, target: KeysTarget) {
        self.asked += 1;
        self.want = Some(target);
    }

    pub(super) fn withdraw(&mut self) {
        self.want = None;
    }

    /// What had the keyboard is gone from the screen.
    pub(super) fn lost(&mut self) {
        self.at = None;
    }

    pub(super) fn took(&mut self, at: Option<KeysTarget>, asked: Option<u64>) {
        match asked {
            Some(asked) if asked == self.asked => self.want = None,
            // An older request carried out late: the newer one still waits.
            Some(_) => {}
            // Nothing having the keys any more is what follows from a view
            // going away, and says nothing of what the person wants.
            None if at.is_none() => {}
            None => {
                self.want = None;
                self.moved += 1;
            }
        }
        self.at = at;
    }
}
