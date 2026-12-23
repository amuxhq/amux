//! A step an agent took, as a row of its chat.

use std::time::Duration;

use app_core::feed::FeedAct;
use app_core::kit::{ChatId, Shared};
use app_core::{Act, CallPhase, ExploreVerb, Placement, Row, RowKind};
use app_desk::DeskIntent;
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{Align, El, Offer, column, mark, maybe, nothing, rich, row, words};
use gui::text::span;

use crate::theme::*;
use crate::{icons, words as said};

#[derive(Clone, PartialEq)]
pub struct Step {
    pub chat: ChatId,
    pub row: Shared<Row>,
    /// Its detail is open.
    pub open: bool,
    /// The agent is at it: how long it has been, where that is its own time.
    pub live: Option<Option<String>>,
    /// The next row is a step of the same run.
    pub goes_on: bool,
}

/// What a step's line says, whatever kind of step it is.
struct Line {
    icon: Drawing,
    verb: String,
    subject: String,
    /// The subject is a path, whose end says which it is.
    path: bool,
    facts: String,
    /// The command under the words that describe it.
    under: Option<String>,
    failed: bool,
    /// What it printed last, and how many lines came before.
    tail: Vec<String>,
    before: u32,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            icon: icons::WRENCH,
            verb: String::new(),
            subject: String::new(),
            path: false,
            facts: String::new(),
            under: None,
            failed: false,
            tail: Vec::new(),
            before: 0,
        }
    }
}

/// Nothing for a row that is no step.
pub fn step_row(step: &Step) -> El<DeskIntent> {
    // A folded run draws one line for all of its steps.
    let folded = matches!(step.row.placement, Placement::Folded { kept: false, .. });
    let Some(line) = line(&step.row).filter(|_| !folded) else {
        return nothing();
    };
    // While the agent is at it, a clock stands for how it goes.
    let facts = match &step.live {
        Some(Some(clock)) => clock.clone(),
        _ => line.facts,
    };
    let ink = if line.failed { FAILURE } else { SECONDARY };
    let opens = !line.tail.is_empty();
    let chevron = match step.open {
        true => icons::CHEVRON_DOWN,
        false => icons::CHEVRON_RIGHT,
    };
    let subject = words(span(line.subject.clone(), CODE, SECONDARY)).lines(1);
    let head = row([
        words(span(line.verb, ROW, ink)).lines(1),
        match (line.subject.is_empty(), line.path) {
            (true, _) => nothing(),
            (false, true) => subject.cut_start(),
            (false, false) => subject,
        },
        maybe(Some(facts).filter(|facts| !facts.is_empty()), |facts| {
            words(span(facts, ROW.even_digits(), TERTIARY))
                .lines(1)
                .stiff()
        }),
        match opens {
            true => mark(chevron, 12.0, TERTIARY).hover_ink(SECONDARY),
            false => nothing(),
        },
    ])
    .gap(7.0)
    .height(20.0);
    let head = match opens {
        true => head.press(Offer::Ready(DeskIntent::Act(Act::Feed(
            step.chat.clone(),
            FeedAct::Detail(step.row.id.clone()),
        )))),
        false => head,
    };
    row([
        // In the middle of the first line.
        match step.live {
            Some(_) => row([dot(ink)]).pad_xy(4.0, 0.0),
            None => row([mark(line.icon, 14.0, ink)]),
        }
        .height(20.0),
        column([
            row([head]),
            maybe(line.under, |command| {
                words(span(command, SMALL_CODE, TERTIARY)).lines(1)
            }),
            match step.open {
                true => tail(&line.tail, line.before),
                false => nothing(),
            },
        ])
        .gap(4.0)
        .grow(),
    ])
    .gap(12.0)
    .cross(Align::Start)
    .pads([1.0, 0.0, if step.goes_on { 8.0 } else { 14.0 }, 2.0])
}

/// The agent is at work here.
fn dot(ink: Shade) -> El<DeskIntent> {
    let round = column([]).size(6.0, 6.0).round(3.0).fill(ink);
    round.breathes(Duration::from_millis(1600))
}

fn tail(lines: &[String], before: u32) -> El<DeskIntent> {
    let before = (before > 0).then(|| format!("{before} earlier lines"));
    column([
        maybe(before, |before| words(span(before, SMALL, TERTIARY))),
        rich([span(lines.join("\n"), SMALL_CODE, SECONDARY)]).leading(2.0),
    ])
    .gap(4.0)
    .pad_xy(12.0, 9.0)
    .fill(INSET)
    .border(1.0, LINE)
    .round(CONTROL)
}

fn line(row: &Row) -> Option<Line> {
    let decision = row.decision.as_ref();
    match &row.kind {
        RowKind::Command {
            command,
            description,
            state,
            exit_code,
            output_tail,
            output_lines,
            duration_ms,
            ..
        } => {
            let described = said::first_line(description).trim();
            let ended = match exit_code {
                Some(0) => String::new(),
                Some(code) => format!("exit {code}"),
                None if *state == CallPhase::Failed => "failed".to_owned(),
                None => String::new(),
            };
            let took = duration_ms.map(said::duration).unwrap_or_default();
            let common = Line {
                icon: icons::TERMINAL,
                failed: *state == CallPhase::Failed,
                before: output_lines.saturating_sub(output_tail.len() as u32),
                tail: output_tail.clone(),
                ..Line::default()
            };
            let command = said::first_line(command);
            Some(if described.is_empty() {
                let run = ["Wants to run", "Running", "Ran"];
                Line {
                    verb: said::verb(*state, decision, run).to_owned(),
                    subject: command.to_owned(),
                    facts: said::facts([ended, took]),
                    ..common
                }
            } else {
                let stands = match state {
                    CallPhase::Failed => "",
                    state => said::state(*state, decision.is_some()),
                };
                Line {
                    verb: described.to_owned(),
                    facts: said::facts([ended, took, stands.to_owned()]),
                    under: Some(format!("$ {command}")),
                    ..common
                }
            })
        }
        RowKind::Explore {
            verb,
            subject,
            state,
            ..
        } => Some(Line {
            icon: match verb {
                ExploreVerb::Read => icons::FILE_TEXT,
                ExploreVerb::Search => icons::SEARCH,
                ExploreVerb::List => icons::FOLDER,
                ExploreVerb::Fetch | ExploreVerb::WebSearch => icons::GLOBE,
            },
            verb: said::explored(*verb).to_owned(),
            subject: subject.clone(),
            path: true,
            facts: said::state(*state, decision.is_some()).to_owned(),
            failed: *state == CallPhase::Failed,
            ..Line::default()
        }),
        RowKind::ToolCall {
            server,
            tool,
            fact,
            state,
            ..
        } => {
            let failed = *state == CallPhase::Failed;
            let ended = if failed { "failed" } else { "" };
            let used = ["Wants to use", "Using", "Used"];
            Some(Line {
                icon: icons::WRENCH,
                verb: said::verb(*state, decision, used).to_owned(),
                subject: said::facts([server.clone(), tool.clone()]),
                facts: said::facts([fact.clone(), ended.to_owned()]),
                failed,
                ..Line::default()
            })
        }
        _ => None,
    }
}
