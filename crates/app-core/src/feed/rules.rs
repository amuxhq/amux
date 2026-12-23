use super::{Feed, FeedAct, Opening};
use crate::kit::{Blob, ChatId, Cx, Effect, Ms};
use crate::{Act, Offer, TurnToggle};

/// How long a chat may take to show its rows before it says it is loading.
const SLOW_MS: Ms = 400;

impl Feed {
    pub fn act(&mut self, chat: &ChatId, act: FeedAct, cx: &mut Cx<'_>) {
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        let state = session.state();
        match act {
            FeedAct::Turn(turn) => {
                self.folded += 1;
                match crate::toggle_turn(state, turn, &mut self.fold.turns) {
                    // The reader stays with what they opened, rather than
                    // be carried on to the newest row as its work comes.
                    TurnToggle::Opened => {
                        cx.reader_at_newest(chat, false);
                        cx.open_turn(chat, turn);
                    }
                    TurnToggle::Retried => {
                        cx.close_turn(chat, turn);
                        cx.open_turn(chat, turn);
                    }
                    TurnToggle::Closed => cx.close_turn(chat, turn),
                }
            }
            FeedAct::Run(member) => {
                self.folded += 1;
                crate::toggle_run(state, &member, &mut self.fold.runs);
            }
            FeedAct::Group(member) => {
                self.folded += 1;
                crate::toggle_group(state, &member, &mut self.fold.groups);
            }
            FeedAct::Detail(key) => {
                self.folded += 1;
                if !self.fold.expanded.remove(&key) {
                    self.fold.expanded.insert(key);
                }
            }
            FeedAct::Reading { newest, at } => {
                self.at = at;
                self.stop_looking();
                cx.reader_at_newest(chat, newest);
            }
            FeedAct::Shows { newest, at } => {
                self.at = at;
                if !self.is_looking() {
                    cx.reader_at_newest(chat, newest);
                }
            }
            FeedAct::ToNewest => self.to_newest(chat, cx),
            FeedAct::Older => cx.read_older(chat),
            FeedAct::Message(order) => self.go_to_message(chat, order, cx),
            FeedAct::PreviousMessage => self.step_message(chat, true, cx),
            FeedAct::NextMessage => self.step_message(chat, false, cx),
            FeedAct::LookAt(order) => self.look_at(chat, order, cx),
            FeedAct::LookAway => self.look_away(),
            FeedAct::Step(key) => self.go_to_step(chat, key, cx),
            FeedAct::Fetch(hash) => {
                if session.blob(&hash.0).is_none() {
                    cx.fetch_blob(chat, &hash.0);
                }
            }
            FeedAct::Open(file) => {
                // One that failed is fetched again.
                cx.fetch_blob(chat, &file.hash);
                self.opening = Some(Opening {
                    again: Offer::Hidden,
                    put_away: Offer::Ready(Act::Feed(chat.clone(), FeedAct::DropOpening)),
                    file,
                    failed: None,
                });
            }
            FeedAct::DropOpening => self.opening = None,
            // The chat's pages open it: a link to `localhost` means the
            // agent's device.
            FeedAct::Link(_) | FeedAct::GoTo(_) => {}
        }
    }

    /// The reader goes to the newest row and follows it.
    pub fn to_newest(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        self.stop_looking();
        self.at = None;
        self.to_newest += 1;
        cx.reader_at_newest(chat, true);
    }

    /// The person went on to something else: what they asked to see before
    /// does not come up over it.
    pub fn stop_opening(&mut self) {
        self.opening = None;
    }

    /// Opens the picture or file the person pressed once it is here, under
    /// a name that is a file's.
    fn open_landed(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let opening = self.opening.as_mut();
        let Some(opening) = opening.filter(|opening| opening.failed.is_none()) else {
            return;
        };
        let session = cx.told().session(chat);
        match session.and_then(|session| session.blob(&opening.file.hash)) {
            Some(Blob::Fetching) => {}
            Some(Blob::Ready(_)) => {
                let mut file = opening.file.clone();
                file.name = ui_format::saved_file_name(&file.name, &file.mime);
                self.opening = None;
                cx.effect(Effect::ShowFile(file));
            }
            Some(Blob::Failed(why)) => {
                let again = FeedAct::Open(opening.file.clone());
                opening.failed = Some(why.clone());
                opening.again = Offer::Ready(Act::Feed(chat.clone(), again));
            }
            None => self.opening = None,
        }
    }

    pub fn settle(&mut self, chat: &ChatId, open: bool, cx: &mut Cx<'_>) {
        let now = cx.now;
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        let state = session.state();
        let before = self.fold.clone();
        let unread = crate::settle_fold(state, &mut self.fold);
        if self.fold != before {
            self.folded += 1;
        }
        let empty = open
            && !state.has_snapshot()
            && state.transcript().is_empty()
            && crate::prompts_underway(state).is_empty()
            && state.queue().is_empty();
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
        if !open {
            self.stop_opening();
        }
        self.open_landed(chat, cx);
        self.hear_sought(chat, cx);
    }
}

/// Whether a link an agent wrote is a web page or an email address. What an
/// agent writes may have been put in its mouth by something it read, and any
/// other kind of link hands a press to whichever program claims it, this one
/// included.
pub(crate) fn opens(url: &str) -> bool {
    let scheme = url.split_once(':').map(|(scheme, _)| scheme);
    let schemes = ["https", "http", "mailto"];
    scheme.is_some_and(|scheme| schemes.iter().any(|one| scheme.eq_ignore_ascii_case(one)))
}
