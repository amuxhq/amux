use app_core::kit::ChatId;
use app_core::{ChatPane, Row};
use app_desk::{DeskIntent, DeskScreen, Rail};
use gui::el::{Align, El, column, nothing, part, row, scroll};

use crate::composer::{Composing, composer};
use crate::open_chat;
use crate::step::{Step, step_row};
use crate::theme::*;
use crate::title::{Title, title_row};

/// The main window.
pub fn screen(desk: &DeskScreen) -> El<DeskIntent> {
    let agents = desk.frame.rail == Rail::Agents;
    column([
        part(Title::of(desk), title_row),
        row([
            column([]).width(RAIL_WIDTH),
            row([
                match agents && desk.frame.menu.sidebar_shown {
                    true => row([
                        column([]).grow().fill(SIDEBAR),
                        column([]).width(1.0).fill(LINE),
                    ])
                    .cross(Align::Stretch)
                    .width(SIDEBAR_WIDTH + 1.0),
                    false => nothing(),
                },
                match agents {
                    true => chat(desk),
                    false => nothing(),
                },
            ])
            .cross(Align::Stretch)
            .grow()
            .fill(CONTENT)
            .border(1.0, EDGE)
            .round(CARD_CORNER)
            .clip(),
        ])
        .cross(Align::Stretch)
        .grow_down()
        .pads([0.0, GAP, GAP, 0.0]),
    ])
}

fn chat(desk: &DeskScreen) -> El<DeskIntent> {
    let Some((id, chat)) = open_chat(desk) else {
        return nothing();
    };
    let steps = steps(id, chat).map(|step| {
        let row = step.row.clone();
        part(step, step_row).id(&row.id)
    });
    column([
        scroll(
            column(steps)
                .pads([16.0, GUTTER, 0.0, GUTTER])
                .grow()
                .most_width(READING_WIDTH + 2.0 * GUTTER)
                .side(Align::Middle),
        ),
        column([part(composing(chat), composer)])
            .pads([0.0, GUTTER, 18.0, GUTTER])
            .grow()
            .most_width(READING_WIDTH + 2.0 * GUTTER)
            .side(Align::Middle),
    ])
    .grow()
}

fn composing(chat: &ChatPane) -> Composing {
    let host = chat.agent.card.as_ref().map(|card| card.host.clone());
    Composing {
        composer: chat.composer.clone(),
        agent: chat.agent.name.clone(),
        host: host.unwrap_or_default(),
    }
}

fn steps(id: &ChatId, chat: &ChatPane) -> impl Iterator<Item = Step> {
    chat.rows.iter().enumerate().map(|(at, row)| {
        let run = |row: &Row| row.run.as_ref().map(|run| run.last.clone());
        let next = chat.rows.get(at + 1);
        Step {
            chat: id.clone(),
            row: row.clone(),
            open: chat.feed.expanded.contains(&row.id),
            goes_on: row.run.is_some() && next.is_some_and(|next| run(next) == run(row)),
        }
    })
}
