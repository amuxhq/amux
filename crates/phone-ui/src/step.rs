//! What an agent did, as rows of its chat: a line for each step with its icon
//! before it, and under it what it said or printed. A line down the icons
//! joins the steps of one run.

use std::time::Duration;

use app_core::RowKind;
use gui::color::Shade;
use gui::el::{Align, El, Offer, by_hand, column, mark, maybe, nothing, rich, row, words};
use gui::geom::rect;
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::feed::Run;
use ui_parts::pictures::whole;
use ui_parts::prose::{file_menu, prose};
use ui_parts::said::plural;
use ui_parts::step::{self, Below, Ink, Line, More, Opens};
use ui_parts::{icons, middle};

use crate::does::Do;
use crate::feed::Shown;
use crate::look::*;

/// How wide the column of icons is, and where a line's words start.
const ICONS: f32 = 20.0;
pub const WORDS: f32 = 30.0;
/// Between two steps of one run, and after the last.
const GOES_ON: f32 = 10.0;
const ENDS: f32 = 14.0;
/// More of the same between two lines a finger must tell apart.
const APART: f32 = 12.0;
/// Words no longer than this are never cut on a line.
const KEPT: usize = 24;

/// How tall the line of a run is over what goes on under it.
pub fn run_line_height(look: &Look) -> f32 {
    line_height(look) + GOES_ON
}

fn line_height(look: &Look) -> f32 {
    look.grown(21.0)
}

pub fn run_line(look: &Look, run: &Run<Do>) -> El<Do> {
    joined(look, drawn(look, step::run(run)), run.goes_on)
}

/// The rows a step draws, and nothing for a row that is none.
pub fn step(look: &Look, shown: &Shown) -> El<Do> {
    let step::Lines { lines, below } = step::lines(shown);
    // Lines before the last of a row belong to what goes on under them.
    let last = lines.len().saturating_sub(1);
    let lines = lines.into_iter().enumerate();
    let lines = lines.map(|(at, line)| joined(look, drawn(look, line), at < last || shown.goes_on));
    let below = maybe(below, |below| match below {
        Below::Picture(image) => {
            let one = whole(&look.parts, &shown.of, image, look.parts.pictures.made);
            row([one]).cross(Align::Start).pads([0.0, 0.0, 12.0, WORDS])
        }
        Below::Plan(body) => column([prose(&look.parts, &body.blocks, &shown.leads())])
            .pad(14.0)
            .fill(SUNKEN)
            .round(CONTROL),
    });
    // A line may come right over it and right under it, and each is pressed
    // too.
    let alone = matches!(shown.row.kind, RowKind::KeyAnswer { .. });
    let apart = if alone { APART } else { 0.0 };
    column(lines.chain([below])).pads([apart, 0.0, apart, 0.0])
}

/// A step over the next of its run, with the line between their icons.
fn joined(look: &Look, step: El<Do>, goes_on: bool) -> El<Do> {
    if !goes_on {
        return step.pads([0.0, 0.0, ENDS, 0.0]);
    }
    let (hair, tall) = (look.hair, line_height(look));
    let kids = [step, column([]).fill(LINE)];
    by_hand(kids, move |room| {
        let width = room.width;
        let height = room.height_at(0, width);
        room.put(0, rect(0.0, 0.0, width, height));
        let line = rect((ICONS - hair) / 2.0, tall, hair, height + GOES_ON - tall);
        room.put(1, line);
        height + GOES_ON
    })
}

fn shade(ink: Ink) -> Shade {
    match ink {
        Ink::Quiet => MUTED,
        Ink::Faint => FAINT,
        Ink::Failed => REMOVED,
        Ink::Asks | Ink::You => ACCENT,
    }
}

/// The place of a line's icon, level with its first line of words.
pub fn cell(look: &Look, icon: El<Do>) -> El<Do> {
    middle(icon).size(ICONS, line_height(look)).stiff()
}

/// The agent is at work here. It fades and does not move.
pub fn working() -> El<Do> {
    let round = column([]).size(6.0, 6.0).round(3.0).fill(MUTED);
    round.breathes(Duration::from_millis(1700))
}

fn drawn(look: &Look, line: Line<Do>) -> El<Do> {
    let icon = match line.works || line.clock.is_some() {
        true => working(),
        false => mark(line.icon, look.grown(14.0).min(ICONS), shade(line.tint)),
    };
    let ink = match (line.failed, line.quiet) {
        (true, _) => REMOVED,
        (false, true) => MUTED,
        (false, false) => INK,
    };
    let stacks = look.stacks();
    let subject = maybe(some(line.subject), |subject| {
        let set = if line.plain {
            look.detail
        } else {
            look.small_mono
        };
        let ink = match line.clock.is_some() || line.path {
            true => INK,
            false => MUTED,
        };
        let one = span(subject, set, ink);
        let subject = match &line.file {
            Some(_) => words(one.dotted(FAINT)),
            None => words(one),
        };
        let subject = match line.path {
            true => subject.cut_start(),
            false => subject.lines(if stacks { 3 } else { 1 }),
        };
        match line.file {
            Some((path, opens)) => subject
                .role(Role::Link)
                .help(path.clone())
                .round(4.0)
                .second_menu(file_menu(&path, opens.clone()))
                .press(Offer::Ready(opens)),
            None => subject,
        }
    });
    let digits = look.caption.even_digits();
    let change = line.change.into_iter().flat_map(|(added, removed)| {
        let added = span(format!("+{added}"), digits, ADDED);
        let removed = (removed > 0).then(|| span(format!(" −{removed}"), digits, REMOVED));
        [added].into_iter().chain(removed)
    });
    let facts = match line.clock {
        Some(clock) => vec![(clock, Ink::Faint)],
        None => line.facts,
    };
    let facts = facts.into_iter().map(|(fact, ink)| {
        // Only what asks for the person stands out from the rest.
        let ink = if ink == Ink::Quiet { Ink::Faint } else { ink };
        span(fact, digits, shade(ink))
    });
    let mut meta: Vec<_> = change.collect();
    for fact in facts {
        if !meta.is_empty() {
            meta.push(span(" · ", digits, FAINT));
        }
        meta.push(fact);
    }
    let of_meta: usize = meta.iter().map(|it| it.words.chars().count()).sum();
    // What is said of a long command is cut before all of the command is.
    let keeps = |what: El<Do>, letters: usize| match letters <= KEPT {
        true => what.stiff(),
        false => what,
    };
    let verb = maybe(some(line.verb), |verb| {
        let letters = verb.chars().count();
        let verb = words(span(verb, look.detail, ink));
        match stacks {
            true => verb,
            false => keeps(verb.lines(1), letters),
        }
    });
    let meta = match meta.is_empty() {
        true => nothing(),
        false if stacks => rich(meta),
        false => keeps(rich(meta).lines(1), of_meta),
    };
    let opens = match line.opens {
        Opens::Nothing => nothing(),
        Opens::Chat => mark(icons::CHEVRON_RIGHT, look.grown(13.0), FAINT),
        Opens::More(open) => {
            let icon = if open {
                icons::CHEVRON_DOWN
            } else {
                icons::CHEVRON_RIGHT
            };
            mark(icon, look.grown(13.0), FAINT)
        }
    };
    let said = match stacks {
        true => column([verb, subject, meta]).gap(2.0).grow(),
        false => {
            let named = row([verb, subject]).gap(7.0).grow();
            row([named, meta]).gap(7.0).grow()
        }
    };
    let cross = if stacks { Align::Start } else { Align::Middle };
    let head = row([cell(look, icon), row([said, opens]).gap(6.0).grow()])
        .gap(WORDS - ICONS)
        .cross(cross)
        .least(0.0, line_height(look));
    let head = match line.does {
        Offer::Hidden => head,
        does => head.round(CONTROL).press(does),
    };
    let head = match line.opens {
        Opens::More(open) => head.folds(open),
        Opens::Chat | Opens::Nothing => head,
    };
    let under = |what: El<Do>| column([what]).pads([3.0, 0.0, 0.0, WORDS]);
    let command = maybe(line.command, |command| {
        under(words(span(command, look.small_mono, FAINT)).lines(2))
    });
    let note = maybe(line.note, |note| {
        under(words(span(note, look.small_mono, FAINT)).lines(3))
    });
    let refused = maybe(line.refused, |refused| {
        let refused = span(format!("“{refused}”"), look.detail, MUTED);
        under(words(refused).lines(2))
    });
    let more = line
        .more
        .into_iter()
        .map(|more| under(says_more(look, more)));
    column([head, command, note, refused].into_iter().chain(more))
}

fn some(words: String) -> Option<String> {
    Some(words).filter(|words| !words.is_empty())
}

fn says_more(look: &Look, more: More) -> El<Do> {
    let all = |said: El<Do>, most: Option<usize>| match most {
        Some(most) => said.lines(most),
        None => said,
    };
    match more {
        More::Aloud(text, most) => all(words(span(text, look.detail, MUTED)), most),
        More::Printed(text, most) => all(words(span(text, look.small_mono, MUTED)), most),
        More::Tail {
            lines,
            all,
            trimmed,
            failed,
        } => {
            let before = (all as usize).saturating_sub(lines.len());
            let before = (before > 0)
                .then(|| format!("… {}", plural(before, "earlier line", "earlier lines")));
            let trimmed = trimmed.then(|| "… earlier output trimmed".to_owned());
            let before: Vec<_> = trimmed.into_iter().chain(before).collect();
            let ink = if failed { REMOVED } else { MUTED };
            column([
                maybe(some(before.join("\n")), |before| {
                    words(span(before, look.caption, FAINT))
                }),
                words(span(lines.join("\n"), look.small_mono, ink)),
            ])
            .gap(3.0)
        }
    }
}
