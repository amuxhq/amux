//! A comment half written outlives the app. It is kept on this device alone:
//! the agent's device has it once it is saved.

use prost::Message as _;

use super::writing::{Kept, Writing};
use super::{Look, Review};
use crate::kit::{ChatId, Cx, Effect, Ms, Words};

/// How long after a letter it is kept.
const SAVE_AFTER_MS: Ms = 500;

#[derive(Debug, Default)]
pub(super) struct Keeping {
    asked: bool,
    /// Absent until it is read, so nothing is written over before.
    kept: Option<Kept>,
    save_at: Option<Ms>,
}

fn name(chat: &ChatId) -> String {
    let agent = chat.agent.agent.iter();
    let agent: String = agent.map(|byte| format!("{byte:02x}")).collect();
    format!("review/writing/{agent}")
}

/// The agent is deleted, and what was being written on its work with it.
pub fn forget(chat: &ChatId, cx: &mut Cx<'_>) {
    cx.effect(Effect::Keep {
        name: name(chat),
        bytes: None,
    });
}

impl Review {
    pub(super) fn read_kept(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        if self.keeping.kept.is_some() || !(self.page.shown || self.keeping.asked) {
            return;
        }
        if !self.keeping.asked {
            self.keeping.asked = true;
            cx.effect(Effect::ReadKept { name: name(chat) });
        }
        let Some(bytes) = cx.kept(&name(chat)) else {
            return;
        };
        let kept = bytes.and_then(|bytes| Kept::decode(&*bytes).ok());
        let kept = kept.unwrap_or_default();
        self.keeping.kept = Some(kept.clone());
        // One begun before it was read is what they are at now.
        if self.writing.is_some() {
            return;
        }
        let Some((writing, words)) = Writing::of_kept(kept) else {
            return;
        };
        // The page asked for meanwhile comes up under it.
        let over = |look: &mut Look| look.over = Some(writing.id.clone());
        let asking = self.page.asking.as_mut().map(|(look, _)| look);
        self.page.look.iter_mut().chain(asking).for_each(over);
        if self.page.going.is_none() {
            self.page.go(writing.path.clone(), writing.place());
        }
        self.words.give(Words::plain(words));
        self.writing = Some(writing);
    }

    /// Keeps what changed: a letter shortly after it, the end of the writing
    /// at once.
    pub(super) fn keep(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let half = self.writing.as_ref().filter(|_| self.half_written());
        let now = half.map(|writing| writing.kept(&self.words.words().text));
        let now = now.unwrap_or_default();
        let Keeping { kept, save_at, .. } = &mut self.keeping;
        let Some(kept) = kept.as_mut().filter(|kept| **kept != now) else {
            *save_at = None;
            return;
        };
        let nothing = now == Kept::default();
        let at = *save_at.get_or_insert(cx.now + SAVE_AFTER_MS);
        if at > cx.now && !nothing && !cx.facts().leaving() {
            cx.wake(at);
            return;
        }
        *save_at = None;
        cx.effect(Effect::Keep {
            name: name(chat),
            bytes: (!nothing).then(|| now.encode_to_vec()),
        });
        *kept = now;
    }
}
