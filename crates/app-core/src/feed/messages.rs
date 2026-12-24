//! Going back to something the person said, and to a step an agent took.

use std::collections::{BTreeMap, BTreeSet};

use ui_state::{HeldTurn, Key};

use super::{Feed, FeedAct, NotRead};
use crate::kit::{Asked, ChatId, Cx, Memo, Older, Shared, Told};
use crate::{Act, Offer};

/// How many messages are read at a time for their cards, and how near the
/// end of those the reader comes before the next are read.
const CARDS_READ: usize = 32;
const CARDS_BESIDE: usize = 8;
/// The most of a message or its answer a card says.
const CARD_WORDS: usize = 200;
/// Fewer messages than this are found by scrolling.
const WORTH_MARKING: usize = 3;

/// Where one of the person's messages is in its chat.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MessageMark {
    /// Its place in the chat, which never changes.
    pub order: u64,
    /// The row that draws it, while the chat holds it.
    pub row: Option<Key>,
}

/// One of the person's messages as a small card shows it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MessageCard {
    pub order: u64,
    pub at_ms: i64,
    /// Its first words, as plain text; empty when it was only attachments.
    pub text: String,
    /// The first words of the answer; empty while there is none.
    pub answer: String,
}

/// The list goes to this row. Each has a number of its own, so asking for
/// the same row twice goes twice.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Jump {
    pub row: Key,
    pub number: u64,
}

/// The person's messages over the whole chat, held here or not.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct RulerView {
    /// Enough of them to be worth marking.
    pub shown: bool,
    pub marks: Shared<Vec<MessageMark>>,
    /// What the messages looked at so far say.
    pub cards: Shared<Vec<MessageCard>>,
    /// The one being read, or on the way to being shown.
    pub at: Option<u64>,
    /// The one looked at, until the reader looks away or goes to one.
    pub looked_at: Option<u64>,
    pub previous: Offer,
    pub next: Offer,
}

#[derive(Debug, Default)]
pub(super) struct Messages {
    seeking: Option<Seeking>,
    /// Whether the reader followed the newest row before they went looking.
    followed: bool,
    pub jump: Option<Jump>,
    /// The message the reader was taken to, until they move.
    landed: Option<u64>,
    pub not_read: Option<NotRead>,
    cards: BTreeMap<u64, MessageCard>,
    /// Moves with every card.
    carded: u64,
    /// Those asked for since the reader last looked away, unless they came
    /// with an answer from further back than the chat holds.
    looked: BTreeSet<u64>,
    looks_at: Option<u64>,
    away: bool,
    asked: Vec<Asked<wire::ListMessagesResponse>>,
    /// By [`ui_state::SessionState::settled`], as they are of the whole
    /// chat, and by how many there are, as one may be of a message that is
    /// not among the rows yet.
    marks: Memo<(u64, usize), Vec<MessageMark>>,
    shown: Memo<u64, Vec<MessageCard>>,
}

#[derive(Debug)]
enum Seeking {
    Message(u64),
    Step {
        key: Key,
        /// Where it is in the chat, while that is not known.
        place: Option<Asked<wire::GetItemResponse>>,
        order: Option<u64>,
    },
}

impl Feed {
    pub(super) fn go_to_message(&mut self, chat: &ChatId, order: u64, cx: &mut Cx<'_>) {
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        let transcript = session.state().transcript();
        let known = transcript.marks().unwrap_or_default();
        if known.binary_search(&order).is_err() {
            return;
        }
        let newest = transcript.iter().next_back().map(|held| held.item.order);
        let held = transcript.at(order).is_some();
        self.messages.looks_at = None;
        self.seek(chat, Seeking::Message(order), cx);
        if held {
            return;
        }
        // One that came while the reader was in the chat's history is held
        // for them below the rows, not above.
        let below = newest.is_some_and(|newest| newest < order);
        cx.reader_at_newest(chat, below);
        if !below {
            cx.read_back_to(chat, order);
        }
    }

    pub(super) fn go_to_step(&mut self, chat: &ChatId, key: Key, cx: &mut Cx<'_>) {
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        let held = session.state().transcript().get(&key);
        let order = held.map(|held| held.item.order);
        let place = order.is_none().then(|| {
            let key = key.clone();
            cx.copy(chat).ask(wire::GetItemRequest {
                key,
                ..Default::default()
            })
        });
        self.seek(chat, Seeking::Step { key, place, order }, cx);
        if order.is_some() {
            self.unhide(chat, cx);
        }
    }

    fn seek(&mut self, chat: &ChatId, to: Seeking, cx: &Cx<'_>) {
        let messages = &mut self.messages;
        messages.not_read = None;
        if messages.seeking.is_none() {
            let session = cx.told().session(chat);
            messages.followed = session.is_some_and(|session| session.state().following());
        }
        messages.seeking = Some(to);
    }

    /// Opens the turn and the run the step being sought is in.
    fn unhide(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let Some(Seeking::Step { key, .. }) = &self.messages.seeking else {
            return;
        };
        let key = key.clone();
        let Some(state) = cx.told().session(chat).map(|session| session.state()) else {
            return;
        };
        let transcript = state.transcript();
        let Some(held) = transcript.get(&key) else {
            return;
        };
        let turn = held.item.turn;
        let finished = transcript.turn(turn).is_some_and(HeldTurn::finished);
        let folded = finished && !self.fold.turns.contains(&turn);
        if !crate::run_is_open(state, held.item.order, &self.fold.runs) {
            crate::toggle_run(state, &key, &mut self.fold.runs);
        }
        self.fold.expanded.insert(key);
        self.folded += 1;
        cx.reader_at_newest(chat, false);
        if folded {
            self.act(chat, FeedAct::Turn(turn), cx);
        }
    }

    /// Takes the reader on once what they are looking for is here, or says
    /// why it will not come.
    pub(super) fn hear_sought(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        self.hear_cards(cx);
        if let Some(Seeking::Step { place, order, .. }) = &mut self.messages.seeking
            && let Some(found) = cx.landed(place)
        {
            match found.ok().and_then(|found| found.item) {
                Some(item) => {
                    *order = Some(item.order);
                    cx.reader_at_newest(chat, false);
                    cx.read_back_to(chat, item.order);
                }
                None => self.give_up_looking(chat, Some(NotRead::Failed), cx),
            }
        }
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        let transcript = session.state().transcript();
        let (row, opening) = match &self.messages.seeking {
            None | Some(Seeking::Step { order: None, .. }) => return,
            Some(Seeking::Message(order)) => {
                let held = transcript.at(*order);
                (held.map(|held| held.item.key.clone()), false)
            }
            Some(Seeking::Step { key, .. }) => match transcript.get(key) {
                None => (None, false),
                Some(held) => {
                    let drawn = self
                        .rows(chat, cx.told())
                        .is_some_and(|rows| rows.iter().any(|row| row.id == *key));
                    (drawn.then(|| key.clone()), session.reads(held.item.turn))
                }
            },
        };
        if let Some(row) = row {
            let messages = &mut self.messages;
            messages.landed = match messages.seeking.take() {
                Some(Seeking::Message(order)) => Some(order),
                _ => None,
            };
            let number = messages.jump.as_ref().map_or(0, |jump| jump.number) + 1;
            messages.jump = Some(Jump { row, number });
            cx.reader_at_newest(chat, false);
            return;
        }
        // Held back below the reader's rows, it comes with them.
        let coming = session.state().following() || opening;
        let why = match session.older() {
            Older::Loading => return,
            Older::Idle if coming => return,
            Older::Idle => None,
            Older::Unreachable => {
                let fleet = cx.told().fleet_so_far(&chat.profile);
                let host = fleet.zip(session.state().host());
                let host = host.map(|(fleet, host)| fleet.device_name(host));
                Some(NotRead::Unreachable(host.unwrap_or_default()))
            }
            Older::Failed => Some(NotRead::Failed),
        };
        self.give_up_looking(chat, why, cx);
    }

    /// The reader stays where they are, following again if they were.
    fn give_up_looking(&mut self, chat: &ChatId, why: Option<NotRead>, cx: &mut Cx<'_>) {
        self.messages.seeking = None;
        self.messages.not_read = why;
        cx.reader_at_newest(chat, self.messages.followed);
    }

    pub(super) fn is_looking(&self) -> bool {
        self.messages.seeking.is_some()
    }

    /// The reader goes somewhere else, so what comes now moves nobody.
    pub(super) fn stop_looking(&mut self) {
        self.messages.seeking = None;
        self.messages.landed = None;
        self.messages.not_read = None;
    }

    /// On to the next of the person's messages, or back to the one before.
    pub(super) fn step_message(&mut self, chat: &ChatId, back: bool, cx: &mut Cx<'_>) {
        let Some(at) = self.message_at(chat, cx.told()) else {
            return;
        };
        let session = cx.told().session(chat);
        let marks = session.and_then(|session| session.state().transcript().marks());
        let marks = marks.unwrap_or_default();
        let Ok(index) = marks.binary_search(&at) else {
            return;
        };
        let next = if back {
            // Part way down an answer, the way back is first to its question.
            let within = self.going().is_none() && self.past(chat, at, cx.told());
            marks[if within {
                index
            } else {
                index.saturating_sub(1)
            }]
        } else {
            match marks.get(index + 1) {
                Some(next) => *next,
                // After the last message is the end of its answer.
                None => return self.to_newest(chat, cx),
            }
        };
        self.go_to_message(chat, next, cx);
    }

    /// The message the reader is being, or was just, taken to.
    fn going(&self) -> Option<u64> {
        match &self.messages.seeking {
            Some(Seeking::Message(order)) => Some(*order),
            _ => self.messages.landed,
        }
    }

    /// Where the row the reader reads from is in the chat.
    fn reads_from(&self, chat: &ChatId, told: &Told) -> Option<(u64, i32)> {
        let spot = self.at.as_ref()?;
        let rows = self.rows(chat, told)?;
        let row = rows.iter().find(|row| row.id == spot.row)?;
        Some((row.order, spot.below))
    }

    /// Whether the message at `order` begins above where the reader reads.
    fn past(&self, chat: &ChatId, order: u64, told: &Told) -> bool {
        self.reads_from(chat, told)
            .is_some_and(|(at, below)| at > order || (at == order && below < 0))
    }

    /// The message being read: the last to begin by where the reader reads,
    /// or the newest at the end of the chat.
    fn message_at(&self, chat: &ChatId, told: &Told) -> Option<u64> {
        let state = told.session(chat)?.state();
        let marks = state.transcript().marks()?;
        let newest = *marks.last()?;
        if let Some(going) = self.going() {
            return Some(going);
        }
        if state.following() {
            return Some(newest);
        }
        let Some((from, _)) = self.reads_from(chat, told) else {
            return Some(newest);
        };
        let began = marks.partition_point(|order| *order <= from);
        Some(marks[began.saturating_sub(1)])
    }

    // --- what the messages say --------------------------------------------

    /// Reads what the messages around this one say, a stretch at a time, as
    /// the reader looks over them. Looking again, those the chat holds and
    /// those with no answer are read anew: one may have come since.
    pub(super) fn look_at(&mut self, chat: &ChatId, order: u64, cx: &mut Cx<'_>) {
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        let transcript = session.state().transcript();
        let marks = transcript.marks().unwrap_or_default();
        let Ok(index) = marks.binary_search(&order) else {
            return;
        };
        let messages = &mut self.messages;
        messages.looks_at = Some(order);
        if std::mem::take(&mut messages.away) {
            let cards = &messages.cards;
            messages.looked.retain(|order| {
                let answered = cards.get(order).is_some_and(|card| !card.answer.is_empty());
                answered && transcript.at(*order).is_none()
            });
        }
        let first = index.saturating_sub(CARDS_BESIDE) / CARDS_READ * CARDS_READ;
        let last = (index + CARDS_BESIDE) / CARDS_READ * CARDS_READ + CARDS_READ;
        let wanted = &marks[first..last.min(marks.len())];
        let wanted = wanted
            .iter()
            .filter(|order| messages.looked.insert(**order));
        let (held, missing): (Vec<u64>, Vec<u64>) =
            wanted.partition(|order| transcript.at(**order).is_some());
        for order in held {
            if let Some(preview) = transcript.message_preview(order) {
                messages.cards.insert(order, card(preview));
                messages.carded += 1;
            }
        }
        if !missing.is_empty() {
            let asked = cx.copy(chat).ask(wire::ListMessagesRequest {
                orders: missing,
                ..Default::default()
            });
            messages.asked.push(asked);
        }
    }

    pub(super) fn look_away(&mut self) {
        self.messages.away = true;
        self.messages.looks_at = None;
    }

    fn hear_cards(&mut self, cx: &mut Cx<'_>) {
        let messages = &mut self.messages;
        messages.asked.retain_mut(|asked| {
            let Some(read) = cx.heard(asked) else {
                return true;
            };
            for preview in read.map(|read| read.messages).unwrap_or_default() {
                messages.cards.insert(preview.order, card(preview));
                messages.carded += 1;
            }
            false
        });
    }

    /// The person's messages, for a client with room to mark them.
    pub fn ruler(&self, chat: &ChatId, told: &Told) -> Option<RulerView> {
        let state = told.session(chat)?.state();
        let messages = &self.messages;
        let transcript = state.transcript();
        let orders = transcript.marks().unwrap_or_default();
        let marks = messages.marks.get((state.settled(), orders.len()), || {
            let mark = |order: &u64| MessageMark {
                order: *order,
                row: transcript.at(*order).map(|held| held.item.key.clone()),
            };
            orders.iter().map(mark).collect()
        });
        let offer = |act: FeedAct| match marks.is_empty() {
            true => Offer::Hidden,
            false => Offer::Ready(Act::Feed(chat.clone(), act)),
        };
        Some(RulerView {
            shown: marks.len() >= WORTH_MARKING,
            cards: messages.shown.get(messages.carded, || {
                messages.cards.values().cloned().collect()
            }),
            at: self.message_at(chat, told),
            looked_at: messages.looks_at,
            previous: offer(FeedAct::PreviousMessage),
            next: offer(FeedAct::NextMessage),
            marks,
        })
    }
}

/// A preview as the words its card draws, at most about what two lines hold.
fn card(preview: wire::MessagePreview) -> MessageCard {
    let words = |text: &str| -> String {
        let start: String = text.chars().take(CARD_WORDS * 2).collect();
        let plain = ui_format::plain_words(&start);
        plain.chars().take(CARD_WORDS).collect()
    };
    MessageCard {
        order: preview.order,
        at_ms: preview.at_ms,
        text: words(&preview.text),
        answer: words(&preview.answer),
    }
}
