//! A small mark in the chat's left margin for each message the person sent,
//! the oldest at the top. One is lit: the message being read, or the one
//! under the pointer, with a card beside it of what it says.

use std::time::Duration;

use app_core::Act;
use app_core::feed::{FeedAct, MessageCard, MessageMark, RulerView};
use app_core::kit::ChatId;
use gui::el::{Align, El, Offer, Opens, column, layers, nothing, row, words};
use gui::list::{Go, RowId, Spot, To, list_of};
use gui::text::span;

use crate::does::Do;
use crate::theme::*;
use crate::words::{Now, when};

/// From one mark to the next.
pub const PITCH: f32 = 8.0;
/// The most marks shown at once: a longer chat's ruler is a stretch of it,
/// around the message being read.
const MOST: usize = 63;

#[derive(Clone, Debug, PartialEq)]
struct Mark {
    chat: ChatId,
    order: u64,
    /// Which of how many it is.
    number: (usize, usize),
    lit: Lit,
    /// The message's first words, once they were read.
    says: Option<String>,
    /// What it says, while it is looked at, and when it was sent.
    card: Option<(MessageCard, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Lit {
    No,
    Read,
    Pointed,
}

pub fn ruler(id: &ChatId, view: &RulerView, now: &Now) -> El<Do> {
    if !view.shown {
        return nothing();
    }
    let act = |act| Do::from(Act::Feed(id.clone(), act));
    let shown = view.marks.len().min(MOST);
    let to = |order: u64| To::Row {
        row: RowId::of(order),
        at: Spot::Middle,
        glides: true,
    };
    // It keeps still under the pointer.
    let read = view.at.filter(|_| view.looked_at.is_none());
    let go = read.map(|order| Go::once(order, to(order)));
    let marks = list_of(
        ("ruler", id),
        view.marks.clone(),
        |mark| RowId::of(mark.order),
        mark_at(id, view, now),
        mark,
    );
    let marks = marks.about(PITCH).fades(28.0, CONTENT).go(go);
    let marks = match view.at {
        Some(order) => marks.starts(move |_| to(order)),
        None => marks,
    };
    marks
        .el()
        .height(PITCH * shown as f32)
        .left(act(FeedAct::LookAway))
        .name("Your messages")
}

fn mark_at(
    id: &ChatId,
    view: &RulerView,
    now: &Now,
) -> impl Fn(&[MessageMark], usize) -> Mark + 'static {
    let (chat, read, looked_at) = (id.clone(), view.at, view.looked_at);
    let cards = view.cards.clone();
    let card = cards.iter().find(|card| Some(card.order) == looked_at);
    let card = card.map(|card| (card.clone(), when(card.at_ms, now)));
    move |marks, at| {
        let order = marks[at].order;
        let lit = match looked_at {
            Some(looked_at) if looked_at == order => Lit::Pointed,
            None if read == Some(order) => Lit::Read,
            _ => Lit::No,
        };
        let known = cards.binary_search_by_key(&order, |card| card.order);
        let says = known.ok().map(|at| cards[at].text.clone());
        Mark {
            chat: chat.clone(),
            order,
            says: says.filter(|says| !says.is_empty()),
            number: (at + 1, marks.len()),
            lit,
            card: card.clone().filter(|_| lit == Lit::Pointed),
        }
    }
}

fn mark(mark: &Mark) -> El<Do> {
    let act = |act| Do::from(Act::Feed(mark.chat.clone(), act));
    let (width, ink) = match mark.lit {
        Lit::No => (7.0, MARK),
        Lit::Read => (12.0, MARK_READ),
        Lit::Pointed => (12.0, TEXT),
    };
    let line = column([]).size(width, 1.5).fill(ink).round(0.75);
    let line = line.side(Align::Start).level(Align::Middle);
    let (number, of) = mark.number;
    let says = mark.says.clone();
    let name = says.unwrap_or_else(|| format!("Message {number} of {of}"));
    let what = layers([line])
        .pads([0.0, 0.0, 0.0, 10.0])
        .height(PITCH)
        .grow()
        .name(name)
        .pointed(act(FeedAct::LookAt(mark.order)))
        .press(Offer::Ready(act(FeedAct::Message(mark.order))))
        // One for every message ever sent is no way for Tab: Previous and
        // Next Message go to them.
        .passed_by(true);
    match &mark.card {
        Some((card, sent)) => what.glances(
            Opens::After(Align::Middle),
            Duration::ZERO,
            card_of(card, sent),
        ),
        None => what,
    }
}

/// The message, when it was sent, and how its answer starts.
fn card_of(card: &MessageCard, sent: &str) -> El<Do> {
    let text = match card.text.is_empty() {
        true => "Attachment",
        false => &card.text,
    };
    let head = row([
        words(span(text.to_owned(), BODY.weight(MEDIUM), TEXT))
            .lines(2)
            .grow(),
        words(span(sent.to_owned(), CAPTION, TERTIARY))
            .lines(1)
            .stiff()
            .pads([2.0, 0.0, 0.0, 0.0]),
    ])
    .gap(12.0)
    .cross(Align::Start);
    let answer = match card.answer.is_empty() {
        true => nothing(),
        false => words(span(card.answer.clone(), SMALL, SECONDARY)).lines(2),
    };
    column([head, answer])
        .gap(3.0)
        .pads([9.0, 12.0, 10.0, 12.0])
        .width(300.0)
        .fill(RAISED)
        .border(1.0, LINE)
        .round(CARD_CORNER)
        .shadow(FLOATING)
}
