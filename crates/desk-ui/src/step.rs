//! What an agent did, as rows of its chat: a line for each step with its
//! icon, and under it what it said or printed.

use std::time::Duration;

use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{Align, El, Offer, column, layers, mark, maybe, nothing, rich, row, words};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::feed::Run;
use ui_parts::pictures::whole;
use ui_parts::prose::prose;
use ui_parts::step::{self, Below, Ink, Line, More, Opens};

use crate::does::Do;
use crate::feed::Shown;
use crate::theme::*;
use crate::{icons, words as said};

/// Where a line's words start, after its icon.
const WORDS: f32 = 28.0;
/// How far the ring of the keyboard stands off a line's words.
pub const RING_X: f32 = 6.0;
pub const RING_Y: f32 = 2.0;
/// Between a line and what is under it, which says more of it.
const UNDER: f32 = 4.0;

/// Words no longer than this are never cut on a line.
const KEPT: usize = 32;

/// How tall it is over what goes on under it.
pub const RUN_LINE: f32 = 20.0 + GOES_ON;
/// Between two steps of one run, and after the last.
const GOES_ON: f32 = 8.0;
const ENDS: f32 = 14.0;

pub fn run_line(run: &Run<Do>) -> El<Do> {
    let ends = if run.goes_on { GOES_ON } else { ENDS };
    drawn(step::run(run)).pads([0.0, 0.0, ends, 0.0])
}

/// The rows a step draws, and nothing for a row that is none.
pub fn step(shown: &Shown) -> El<Do> {
    let step::Lines { lines, below } = step::lines(shown);
    // Lines before the last of a row belong to what goes on under them.
    let last = lines.len().saturating_sub(1);
    let lines = lines.into_iter().enumerate().map(|(at, line)| {
        let goes_on = at < last || shown.goes_on;
        drawn(line).pads([0.0, 0.0, if goes_on { GOES_ON } else { ENDS }, 0.0])
    });
    let below = maybe(below, |below| match below {
        Below::Picture(image) => {
            let one = whole(&LOOK, &shown.of, image, LOOK.pictures.made);
            row([one]).cross(Align::Start).pads([6.0, 0.0, 10.0, WORDS])
        }
        Below::Plan(body) => {
            let body = column([prose(&LOOK, &body.blocks, &shown.leads())])
                .pad(12.0)
                .fill(WELL)
                .round(CARD_CORNER);
            column([body]).pads([8.0, 0.0, 12.0, WORDS])
        }
    });
    column(lines.chain([below]))
}

fn shade(ink: Ink) -> Shade {
    match ink {
        Ink::Quiet => SECONDARY,
        Ink::Faint => TERTIARY,
        Ink::Failed => FAILURE,
        Ink::Asks => ACCENT,
        Ink::You => YOU,
    }
}

fn drawn(line: Line<Do>) -> El<Do> {
    let ink = if line.failed { FAILURE } else { SECONDARY };
    let icon = match line.works || line.clock.is_some() {
        true => working(),
        false => mark(line.icon, 14.0, shade(line.tint)),
    };
    let subject = maybe(some(line.subject), |subject| {
        let set = if line.plain { ROW } else { CODE };
        let ink = if line.clock.is_some() {
            TEXT
        } else {
            SECONDARY
        };
        let one = span(subject, set, ink);
        let subject = match &line.file {
            Some(_) => words(one.dotted(TERTIARY)),
            None => words(one),
        };
        let subject = match line.path {
            true => subject.cut_start(),
            false => subject.lines(1),
        };
        match line.file {
            Some((path, opens)) => {
                let subject = subject.role(Role::Link).help(path);
                // The ring of the keyboard stands off its letters.
                let subject = subject
                    .pad_xy(4.0, 0.0)
                    .round(4.0)
                    .press(Offer::Ready(opens));
                column([column([subject]).pad_xy(-4.0, 0.0)])
            }
            None => subject,
        }
    });
    let digits = ROW.even_digits();
    let change = maybe(line.change, |(added, removed)| {
        let added = span(format!("+{added}"), digits, ADDED);
        let removed = (removed > 0).then(|| span(format!(" −{removed}"), digits, REMOVED));
        rich([added].into_iter().chain(removed)).lines(1).stiff()
    });
    let facts = match line.clock {
        Some(clock) => vec![(clock, Ink::Faint)],
        None => line.facts,
    };
    let facts = facts.into_iter().enumerate().flat_map(|(at, (fact, ink))| {
        let apart = (at > 0).then(|| span(" · ", ROW, TERTIARY));
        apart.into_iter().chain([span(fact, digits, shade(ink))])
    });
    let facts: Vec<_> = facts.collect();
    let has_facts = !facts.is_empty();
    // A long command or path gives way to what is said of it. Only what is
    // long itself is cut with it.
    let keeps = |what: El<Do>, letters: usize| match letters <= KEPT {
        true => what.stiff(),
        false => what,
    };
    let of_facts = facts.iter().map(|fact| fact.words.chars().count()).sum();
    // The face sits low in its line: this puts the middle of its letters at
    // the icon's.
    let raised = |words: El<Do>| words.pads([0.0, 0.0, 2.0, 0.0]);
    let head = row([
        maybe(some(line.verb), |verb| {
            let letters = verb.chars().count();
            keeps(raised(words(span(verb, ROW, ink)).lines(1)), letters)
        }),
        raised(subject),
        raised(change).stiff(),
        match has_facts {
            true => keeps(raised(rich(facts).lines(1)), of_facts),
            false => nothing(),
        },
        match line.opens {
            Opens::Nothing => nothing(),
            Opens::More(true) => chevron(icons::CHEVRON_DOWN),
            Opens::More(false) | Opens::Chat => chevron(icons::CHEVRON_RIGHT),
        },
    ])
    .gap(7.0)
    .grow();
    let head = row([
        layers([icon.side(Align::Middle).level(Align::Middle)]).size(18.0, 20.0),
        head,
    ])
    // The words of a line stand a little in from what is under it.
    .gap(WORDS + 2.0 - 18.0)
    .height(20.0);
    let pressed = line.does != Offer::Hidden;
    let head = match line.does {
        Offer::Hidden => head,
        does => head
            .height(20.0 + 2.0 * RING_Y)
            .pad_xy(RING_X, RING_Y)
            .round(CONTROL)
            .press(does),
    };
    let head = match line.opens {
        Opens::Chat => head.help("Open chat"),
        Opens::More(open) => head.on(open).role(Role::DisclosureTriangle),
        Opens::Nothing => head,
    };
    let head = match pressed {
        true => column([head]).pad_xy(-RING_X, -RING_Y),
        false => head,
    };
    let under = |what: El<Do>| what.pads([UNDER, 0.0, 0.0, WORDS]);
    let said_under = |what: El<Do>| column([what]).pads([UNDER - 1.0, 0.0, 1.0, WORDS + 2.0]);
    let command = maybe(line.command, |command| {
        let command = words(span(command, SMALL_CODE, TERTIARY)).lines(1);
        said_under(command)
    });
    let note = maybe(line.note, |note| {
        said_under(words(span(note, SMALL, SECONDARY)).lines(3))
    });
    let refused = maybe(line.refused, |refused| {
        let refused = span(format!("“{refused}”"), SMALL.italic(), SECONDARY);
        said_under(words(refused).lines(2))
    });
    let more = line
        .more
        .into_iter()
        .map(|more| under(column([says_more(more)])));
    column([head, command, note, refused].into_iter().chain(more))
}

fn says_more(more: More) -> El<Do> {
    match more {
        More::Aloud(text, most) => aloud(&text, most),
        More::Printed(text, most) => printed(&text, most),
        More::Tail {
            lines,
            all,
            trimmed,
            failed,
        } => tail(&lines, all, trimmed, failed),
    }
}

fn some(words: String) -> Option<String> {
    Some(words).filter(|words| !words.is_empty())
}

fn chevron(icon: Drawing) -> El<Do> {
    mark(icon, 12.0, TERTIARY).hover_ink(SECONDARY)
}

/// The agent is at work here. It fades and does not move.
pub fn working() -> El<Do> {
    let round = column([]).size(6.0, 6.0).round(3.0).fill(SECONDARY);
    round.breathes(Duration::from_millis(850))
}

/// Words of prose under a line, all of them or the first few.
fn aloud(text: &str, most: Option<usize>) -> El<Do> {
    let words = words(span(text.to_owned(), ROW, SECONDARY));
    let words = match most {
        Some(most) => words.lines(most),
        None => words,
    };
    column([words]).pads([0.0, 0.0, 0.0, 2.0])
}

/// What it printed or answered, as it came.
fn printed(text: &str, most: Option<usize>) -> El<Do> {
    let words = words(span(text.to_owned(), SMALL_CODE, SECONDARY));
    let words = match most {
        Some(most) => words.lines(most),
        None => words,
    };
    well([words])
}

fn well(what: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    column(what)
        .pad_xy(12.0, 9.0)
        .fill(INSET)
        .border(1.0, LINE)
        .round(CONTROL)
}

/// A command's last lines, and how much came before.
fn tail(lines: &[String], all: u32, trimmed: bool, failed: bool) -> El<Do> {
    let before = (all as usize).saturating_sub(lines.len());
    let before = (before > 0).then(|| {
        let lines = if before == 1 { "line" } else { "lines" };
        format!("… {} earlier {lines}", said::usage::grouped(before as u64))
    });
    let trimmed = trimmed.then(|| "… earlier output trimmed".to_owned());
    let before: Vec<_> = trimmed.into_iter().chain(before).collect();
    let ink = if failed { FAILURE } else { SECONDARY };
    well([
        maybe(some(before.join("\n")), |before| {
            words(span(before, CAPTION, TERTIARY)).pads([0.0, 0.0, 4.0, 0.0])
        }),
        words(span(lines.join("\n"), SMALL_CODE, ink)),
    ])
}
