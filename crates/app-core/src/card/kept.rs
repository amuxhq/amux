//! What an app keeps of its cards from run to run.

use std::collections::BTreeSet;

use prost::Message;

use super::{Overview, Section};
use crate::kit::{ChatId, Cx, Effect, Ms};

const NAME: &str = "cards";
/// How many chats with a layout of their own are kept, the last changed
/// first. An agent deleted from another device is never named here again, so
/// age is what bounds them.
const MOST_CHATS: usize = 200;
/// In how many chats at most a person is shown how to pull the card in.
const MOST_LESSONS: usize = 3;

#[derive(Debug, Default)]
pub struct Cards {
    pub(super) way: Overview,
    /// Absent until it is read: nothing is folded before, so that nothing
    /// written then replaces what was kept.
    kept: Option<Kept>,
    asked: bool,
}

#[derive(Clone, PartialEq, Message)]
struct Kept {
    #[prost(bytes = "vec", tag = "1")]
    folded: Vec<u8>,
    #[prost(message, repeated, tag = "2")]
    chats: Vec<Layout>,
    /// The agents whose chats showed how to pull the card in.
    #[prost(bytes = "vec", repeated, tag = "3")]
    lessons: Vec<Vec<u8>>,
    /// They have pulled it in themselves.
    #[prost(bool, tag = "4")]
    learned: bool,
}

/// One chat's.
#[derive(Clone, PartialEq, Message)]
struct Layout {
    #[prost(bytes = "vec", tag = "1")]
    agent: Vec<u8>,
    #[prost(bool, tag = "2")]
    open: bool,
    #[prost(bytes = "vec", tag = "3")]
    folded: Vec<u8>,
    #[prost(int64, tag = "4")]
    changed_ms: Ms,
}

impl Section {
    fn number(self) -> u8 {
        match self {
            Self::Tasks => 1,
            Self::Background => 2,
            Self::Subagents => 3,
        }
    }
}

impl Cards {
    pub fn new(way: Overview) -> Self {
        Self {
            way,
            ..Self::default()
        }
    }

    pub fn settle(&mut self, cx: &mut Cx<'_>) {
        if !self.asked {
            self.asked = true;
            cx.effect(Effect::ReadKept {
                name: NAME.to_owned(),
            });
        }
        if let Some(bytes) = cx.kept(NAME) {
            let kept = bytes.and_then(|bytes| Kept::decode(&*bytes).ok());
            self.kept = Some(kept.unwrap_or_default());
        }
    }

    /// Whether what was kept has been read, and so may be changed.
    pub(super) fn known(&self) -> bool {
        self.kept.is_some()
    }

    fn layout(&self, chat: &ChatId) -> Option<&Layout> {
        let chats = &self.kept.as_ref()?.chats;
        chats.iter().find(|one| one.agent == chat.agent.agent)
    }

    /// Whether the pane of this chat is open.
    pub(super) fn is_open(&self, chat: &ChatId) -> bool {
        self.layout(chat).is_some_and(|layout| layout.open)
    }

    pub(super) fn folded(&self, chat: &ChatId) -> BTreeSet<Section> {
        let folded = match self.way {
            Overview::Beside => self.kept.as_ref().map(|kept| &kept.folded),
            Overview::Pane => self.layout(chat).map(|layout| &layout.folded),
            Overview::PulledIn => None,
        };
        let folded = folded.map(Vec::as_slice).unwrap_or_default();
        let all = Section::ALL.into_iter();
        all.filter(|section| folded.contains(&section.number()))
            .collect()
    }

    pub(super) fn fold(&mut self, chat: &ChatId, section: Section, cx: &mut Cx<'_>) {
        let toggle = |folded: &mut Vec<u8>| {
            let number = section.number();
            match folded.iter().position(|one| *one == number) {
                Some(at) => drop(folded.remove(at)),
                None => folded.push(number),
            }
        };
        match self.way {
            Overview::Beside => self.change(cx, |kept| toggle(&mut kept.folded)),
            Overview::Pane => self.lay_out(chat, cx, |layout| toggle(&mut layout.folded)),
            Overview::PulledIn => {}
        }
    }

    pub(super) fn open(&mut self, chat: &ChatId, open: bool, cx: &mut Cx<'_>) {
        self.lay_out(chat, cx, |layout| layout.open = open);
    }

    fn lay_out(&mut self, chat: &ChatId, cx: &mut Cx<'_>, change: impl FnOnce(&mut Layout)) {
        let mut layout = self.layout(chat).cloned().unwrap_or_default();
        change(&mut layout);
        layout.agent.clone_from(&chat.agent.agent);
        layout.changed_ms = cx.now;
        self.change(cx, |kept| {
            kept.chats.retain(|one| one.agent != layout.agent);
            // One that is as every chat begins needs no keeping.
            if layout.open || !layout.folded.is_empty() {
                kept.chats.push(layout);
            }
            kept.chats.sort_by_key(|one| -one.changed_ms);
            kept.chats.truncate(MOST_CHATS);
        });
    }

    /// Whether this is a time to show how the card is pulled in, which is
    /// then counted: once in a chat, and never to somebody who has done it.
    pub(super) fn teaches(&mut self, chat: &ChatId, cx: &mut Cx<'_>) -> bool {
        let Some(kept) = &self.kept else { return false };
        if kept.learned
            || kept.lessons.len() >= MOST_LESSONS
            || kept.lessons.contains(&chat.agent.agent)
        {
            return false;
        }
        self.change(cx, |kept| kept.lessons.push(chat.agent.agent.clone()));
        true
    }

    pub(super) fn learned(&mut self, cx: &mut Cx<'_>) {
        if self.kept.as_ref().is_some_and(|kept| !kept.learned) {
            self.change(cx, |kept| {
                kept.learned = true;
                kept.lessons.clear();
            });
        }
    }

    fn change(&mut self, cx: &mut Cx<'_>, change: impl FnOnce(&mut Kept)) {
        if let Some(kept) = &mut self.kept {
            change(kept);
            cx.effect(Effect::Keep {
                name: NAME.to_owned(),
                bytes: Some(kept.encode_to_vec()),
            });
        }
    }
}
