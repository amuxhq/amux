//! Whether the person has read a chat.
//!
//! A chat counts as read once it has been before their eyes for a moment,
//! so that going past one on the way to another leaves it unread. While
//! they stay, what its agent finishes is read as it happens.

use crate::kit::{ChatId, Cx, Ms, Told};

/// How long is a look, and not a chat gone past.
const LOOK_MS: Ms = 1000;

#[derive(Debug, Default)]
pub struct Seen {
    /// Since when it is before their eyes.
    since: Option<Ms>,
}

impl Seen {
    /// Whether they are reading it.
    pub fn settle(&mut self, chat: &ChatId, cx: &mut Cx<'_>) -> bool {
        if !cx.interest(chat).in_front {
            self.since = None;
            return false;
        }
        if self.since.is_none() && !shows_the_news(chat, cx.told()) {
            return false;
        }
        let read_at = *self.since.get_or_insert(cx.now) + LOOK_MS;
        if cx.now < read_at {
            cx.wake(read_at);
        }
        cx.now >= read_at
    }
}

/// Whether what the agent finished last, as its row says, is among the words
/// on screen. A chat just opened may still be at what it said before.
fn shows_the_news(chat: &ChatId, told: &Told) -> bool {
    let Some(session) = told.session(chat) else {
        return false;
    };
    let transcript = session.state().transcript();
    let finished = session.state().agent().unseen_turn;
    let newest = transcript.turns().next_back();
    finished == 0
        || match transcript.turn(finished) {
            Some(turn) => turn.finished(),
            None => newest.is_some_and(|turn| turn.id() > finished),
        }
}
