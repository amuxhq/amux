use ui_view::TurnToggle;

use super::{Feed, FeedAct, FeedNews};
use crate::kit::{ChatId, Cx, Ms};

/// How long a chat may take to show its rows before it says it is loading.
const SLOW_MS: Ms = 400;

impl Feed {
    pub fn act(&mut self, chat: &ChatId, act: FeedAct, cx: &mut Cx<'_>) -> Vec<FeedNews> {
        let Some(session) = cx.told().session(chat) else {
            return Vec::new();
        };
        let state = session.state();
        match act {
            FeedAct::Turn(turn) => {
                self.folded += 1;
                match ui_view::toggle_turn(state, turn, &mut self.fold.turns) {
                    TurnToggle::Opened => cx.open_turn(chat, turn),
                    TurnToggle::Retried => {
                        cx.close_turn(chat, turn);
                        cx.open_turn(chat, turn);
                    }
                    TurnToggle::Closed => cx.close_turn(chat, turn),
                }
            }
            FeedAct::Run(member) => {
                self.folded += 1;
                ui_view::toggle_run(state, &member, &mut self.fold.runs);
            }
            FeedAct::Group(member) => {
                self.folded += 1;
                ui_view::toggle_group(state, &member, &mut self.fold.groups);
            }
            FeedAct::Detail(key) => {
                self.folded += 1;
                if !self.fold.expanded.remove(&key) {
                    self.fold.expanded.insert(key);
                }
            }
            FeedAct::AtNewest(newest) => cx.reader_at_newest(chat, newest),
            FeedAct::ToNewest => self.to_newest(chat, cx),
            FeedAct::Older => cx.read_older(chat),
        }
        Vec::new()
    }

    /// The reader goes to the newest row and follows it.
    pub fn to_newest(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        self.to_newest += 1;
        cx.reader_at_newest(chat, true);
    }

    pub fn settle(&mut self, chat: &ChatId, open: bool, cx: &mut Cx<'_>) {
        let now = cx.now;
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        let state = session.state();
        let before = self.fold.clone();
        let unread = ui_view::settle_fold(state, &mut self.fold);
        if self.fold != before {
            self.folded += 1;
        }
        let empty = open && !state.has_snapshot() && state.transcript().is_empty();
        for turn in unread {
            cx.open_turn(chat, turn);
        }
        if empty {
            let slow_at = *self.empty_since.get_or_insert(now) + SLOW_MS;
            self.slow = slow_at <= now;
            if !self.slow {
                cx.wake(slow_at);
            }
        } else {
            (self.empty_since, self.slow) = (None, false);
        }
    }
}
