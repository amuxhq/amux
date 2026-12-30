//! What an agent runs on, in a few words beside its message, and the panel
//! that is picked from.

use std::rc::Rc;

use app_core::{ControlsSummary, PermissionChoice};
use app_desk::{
    Beside, DeskIntent, DeskOffer, PickerAct, PickerAgent, PickerBeside, PickerModel, PickerOlder,
    PickerRow, PickerView, PickerWay,
};
use gui::brush::Drawing;
use gui::el::{
    self, Align, El, Offer, Opens, column, layers, mark, maybe, nothing, rich, row, space, words,
};
use gui::list::{Go, RowId, Spot, To, list};
use gui::text::span;
use gui::window::Key;
use gui::window::accesskit::Role;

use crate::controls::{Controls, UNUSABLE, help, popover};
use crate::fields::line_field;
use crate::marks::provider_mark;
use crate::theme::*;
use crate::words::{composer as says, facts, offer, picker as said};
use crate::{Do, icons};

/// One height whatever is listed, so that it keeps still under the pointer.
const TALL: f32 = 400.0;
const AGENTS: f32 = 140.0;
const MODELS: f32 = 248.0;
const BESIDE: f32 = 176.0;

/// A chip in a composer's foot: a mark, what it is set to, and the panel over
/// it while it is open. It is called by what it sets and what that is `now`.
pub fn chip(
    icon: El<Do>,
    said: El<Do>,
    name: &str,
    now: &str,
    turn: Offer<Do>,
    panel: Option<(Do, El<Do>)>,
) -> El<Do> {
    if turn == Offer::Hidden {
        return row([icon.stiff(), said])
            .gap(5.0)
            .height(BUTTON)
            .pad_xy(8.0, 0.0);
    }
    let named = match now {
        "" => name.to_owned(),
        now => format!("{name}: {now}"),
    };
    let chip = face(row([icon.stiff(), said]).gap(5.0))
        .name(named)
        .help(help(name, "", &turn))
        .press(turn);
    let above = Opens::Beside(el::Beside {
        below: false,
        align: Align::End,
    });
    match panel {
        Some((close, panel)) => chip.opens(above, close, panel),
        None => chip,
    }
}

/// How such a chip looks, with a sign that it opens something.
pub fn face(said: El<Do>) -> El<Do> {
    row([said, mark(icons::CHEVRON_DOWN, 11.0, TERTIARY).stiff()])
        .gap(5.0)
        .height(BUTTON)
        .pad_xy(8.0, 0.0)
        .round(CONTROL)
        .lights()
}

/// The model, its effort, its permission, and its mode where that is not the
/// usual one.
pub fn runs_on(
    provider: &str,
    controls: &ControlsSummary,
    permission: Option<&PermissionChoice>,
    turn: Offer<Do>,
    picker: Option<&PickerView>,
) -> El<Do> {
    let (model, rest) = says::runs_on(controls, permission);
    if model.is_empty() && rest.is_empty() && turn == Offer::Hidden {
        return nothing();
    }
    let now = facts(rest.iter().map(|(said, _)| said.clone()));
    let now = facts([model.clone(), now].into_iter().filter(|it| !it.is_empty()));
    let model = maybe(Some(model).filter(|it| !it.is_empty()), |model| {
        words(span(model, BODY, TEXT)).lines(1)
    });
    let rest = rest
        .into_iter()
        .enumerate()
        .flat_map(|(at, (said, warns))| {
            let apart = (at > 0).then(|| span(" · ", BODY, SECONDARY));
            let ink = if warns { CAUTION } else { SECONDARY };
            apart.into_iter().chain([span(said, BODY, ink)])
        });
    let rest: Vec<_> = rest.collect();
    let rest = match rest.is_empty() {
        true => nothing(),
        false => rich(rest).lines(1),
    };
    let said = row([model, rest]).gap(5.0);
    let icon = provider_mark(provider, 13.0, SECONDARY).unwrap_or_else(nothing);
    let panel = picker.and_then(|view| Some((close(view)?, panel(view, ""))));
    chip(icon, said, said::WHAT, &now, turn, panel)
}

pub fn close(view: &PickerView) -> Option<Do> {
    offer(&view.close).ready().cloned()
}

/// `device` is the one the agents would run on.
pub fn panel(view: &PickerView, device: &str) -> El<Do> {
    let agents = view.agents.iter().map(|it| Row::Agent {
        agent: it.clone(),
        device: device.to_owned(),
    });
    let agents = [Row::Heading("Agent")].into_iter().chain(agents);
    let agents = match view.agents.is_empty() {
        true => nothing(),
        false => rows("agents", agents.collect(), view.moved).width(AGENTS),
    };
    let models = view.models.iter().cloned().map(Row::Model);
    let models = models.chain(view.older.clone().map(Row::Older));
    let models = models.chain(view.none.map(|why| Row::Said(said::none(why))));
    let models = column([
        search(view).stiff(),
        rows("models", models.collect(), view.moved),
    ])
    .gap(4.0)
    .pads([6.0, 0.0, 0.0, 0.0])
    .width(MODELS);
    let mut beside = Vec::new();
    for it in &view.beside {
        let heading = heading(&it.what);
        let before = beside.iter().rev().find_map(|row| match row {
            Row::Heading(heading) => Some(*heading),
            _ => None,
        });
        if before != Some(heading) {
            beside.push(Row::Heading(heading));
        }
        beside.push(Row::Beside(it.clone()));
    }
    if beside.is_empty() && view.none != Some(app_desk::NoModels::Loading) {
        beside = vec![Row::Heading("Effort"), Row::Quiet(said::NOTHING)];
    }
    let beside = rows("beside", beside, view.moved).width(BESIDE);
    let line = || column([]).width(1.0).fill(LINE);
    let first = match view.agents.is_empty() {
        true => nothing(),
        false => line(),
    };
    let columns = row([agents, first, models, line(), beside])
        .cross(Align::Stretch)
        .leads_across()
        .height(TALL);
    popover(said::WHAT, columns)
}

fn search(view: &PickerView) -> El<Do> {
    let does = |act| Some(Do::Core(DeskIntent::Picker(act)));
    let goes = |way| does(PickerAct::Move(way));
    let field = line_field(("models", view.words.field()), &view.words, BODY, |edit| {
        DeskIntent::Picker(PickerAct::Typed(edit))
    });
    let field = field
        .on(Key::Up, goes(PickerWay::Up))
        .on(Key::Down, goes(PickerWay::Down))
        .on(Key::Left, goes(PickerWay::Left))
        .on(Key::Right, goes(PickerWay::Right))
        .on(Key::Enter, does(PickerAct::Enter));
    let field = field.placeholder(said::SEARCH).el([]).name(said::SEARCH);
    let well = row([mark(icons::SEARCH, 13.0, TERTIARY).stiff(), field.grow()])
        .gap(6.0)
        .height(28.0)
        .pad_xy(8.0, 0.0)
        .fill(WELL)
        .round(CONTROL)
        .leads_to_field();
    column([well]).pad_xy(6.0, 0.0)
}

fn heading(of: &Beside) -> &'static str {
    match of {
        Beside::Effort(_) => "Effort",
        Beside::Permission(_) => "Permission",
        Beside::Mode(_) => "Mode",
    }
}

#[derive(Clone, PartialEq)]
enum Row {
    Heading(&'static str),
    Agent { agent: PickerAgent, device: String },
    Model(PickerModel),
    Older(PickerOlder),
    Beside(PickerBeside),
    Said(&'static str),
    Quiet(&'static str),
}

impl Row {
    fn id(&self) -> RowId {
        match self {
            Row::Heading(said) | Row::Said(said) | Row::Quiet(said) => RowId::of(said),
            Row::Agent { agent, .. } => RowId::of(&agent.agent),
            Row::Model(model) => RowId::of(("model", &model.choice.value)),
            Row::Older(_) => RowId::of("older"),
            Row::Beside(it) => match it.what.row() {
                PickerRow::Effort(value) => RowId::of(("effort", value)),
                PickerRow::Permission(value) => RowId::of(("permission", value)),
                PickerRow::Mode(value) => RowId::of(("mode", value)),
                _ => RowId::of("beside"),
            },
        }
    }

    fn lit(&self) -> bool {
        match self {
            Row::Agent { agent, .. } => agent.lit,
            Row::Model(model) => model.lit,
            Row::Older(older) => older.lit,
            Row::Beside(it) => it.lit,
            Row::Heading(_) | Row::Said(_) | Row::Quiet(_) => false,
        }
    }
}

fn rows(key: &'static str, rows: Vec<Row>, moved: u32) -> El<Do> {
    let lit = rows.iter().find(|row| row.lit()).map(Row::id);
    let to = |row| To::Row {
        row,
        at: Spot::Near,
        glides: false,
    };
    let go = lit
        .filter(|_| moved > 0)
        .map(|row| Go::once(moved, to(row)));
    let list = list(("picker", key), Rc::new(rows), Row::id, drawn);
    let list = list.about(28.0).fades(24.0, RAISED).go(go);
    list.el().pad_xy(6.0, 0.0).grow_down()
}

fn drawn(row: &Row) -> El<Do> {
    let quiet = |said: &'static str, set, ink| words(span(said, set, ink)).lines(1);
    match row {
        Row::Heading(said) => {
            quiet(said, CAPTION.weight(MEDIUM), TERTIARY).pads([13.0, 8.0, 7.0, 8.0])
        }
        Row::Said(said) => quiet(said, BODY, SECONDARY).pads([8.0, 8.0, 8.0, 8.0]),
        Row::Quiet(said) => quiet(said, SMALL, TERTIARY).pad_xy(8.0, 0.0),
        Row::Agent { agent, device } => {
            let icon = provider_mark(&agent.agent, 14.0, SECONDARY).unwrap_or_else(nothing);
            let out = agent.signed_out.then(|| said::signed_out(device));
            let named = body(&agent.name, TEXT);
            let named = column([
                named,
                maybe(out, |out| words(span(out, CAPTION, TERTIARY)).lines(2)),
            ]);
            let what = el::row([icon.stiff(), named.gap(1.0).grow()]).gap(7.0);
            let on = PickerRow::Agent(agent.agent.clone());
            pickable(what, on, agent.lit, Some(agent.chosen), &agent.pick)
        }
        Row::Model(model) => {
            let described = Some(&model.choice.description).filter(|it| !it.is_empty());
            let what = column([
                body(&model.choice.display_name, TEXT),
                maybe(described, |said| {
                    words(span(said.clone(), SMALL, SECONDARY)).lines(1)
                }),
            ]);
            let on = PickerRow::Model(model.choice.value.clone());
            pickable(
                what.gap(1.0),
                on,
                model.lit,
                Some(model.chosen),
                &model.pick,
            )
        }
        Row::Older(older) => {
            let chevron = match older.open {
                true => icons::CHEVRON_DOWN,
                false => icons::CHEVRON_RIGHT,
            };
            let count = words(span(older.count.to_string(), CAPTION, TERTIARY));
            let what = el::row([
                mark(chevron, 11.0, TERTIARY),
                body(said::OLDER, SECONDARY),
                count,
                space(),
            ]);
            pickable(
                what.gap(6.0),
                PickerRow::Older,
                older.lit,
                None,
                &older.turn,
            )
        }
        Row::Beside(it) => {
            let what = match &it.what {
                Beside::Effort(effort) => body(&says::effort(&effort.value), TEXT),
                Beside::Mode(mode) => body(&mode.display_name, TEXT),
                Beside::Permission(choice) => {
                    let (ink, under) = match choice.never_asks {
                        true => (CAUTION, CAUTION.faded(0.8)),
                        false => (TEXT, TERTIARY),
                    };
                    let shield = choice.never_asks.then_some(icons::SHIELD_ALERT);
                    let shield = maybe(shield, |icon: Drawing| mark(icon, 12.0, CAUTION));
                    let name = body(says::permission(choice), ink);
                    let detail = Some(says::permission_detail(choice).to_owned());
                    let detail = detail.filter(|it| !it.is_empty());
                    column([
                        el::row([shield, name]).gap(5.0),
                        maybe(detail, |said| words(span(said, CAPTION, under)).lines(2)),
                    ])
                    .gap(1.0)
                }
            };
            pickable(what, it.what.row(), it.lit, Some(it.chosen), &it.pick)
        }
    }
}

fn body(said: &str, ink: gui::color::Shade) -> El<Do> {
    words(span(said.to_owned(), BODY, ink)).lines(1)
}

/// A row to pick, with a check on its first line where it is the one in
/// force. The arrow keys and the pointer light the same one.
fn pickable(
    what: El<Do>,
    on: PickerRow,
    lit: bool,
    chosen: Option<bool>,
    pick: &DeskOffer,
) -> El<Do> {
    let pick = match offer(pick) {
        Offer::Hidden => Offer::Off(said::NOT_OFFERED.to_owned()),
        pick => pick,
    };
    let can = matches!(pick, Offer::Ready(_));
    let check = chosen.map(|chosen| match chosen {
        true => mark(icons::CHECK, 12.0, ACCENT).stiff(),
        false => layers([]).size(12.0, 12.0).stiff(),
    });
    let check = maybe(check, |check| check.pads([4.0, 0.0, 0.0, 0.0]));
    let row = row([what.grow(), check])
        .gap(6.0)
        .cross(Align::Start)
        .pad_xy(8.0, 6.0)
        .round(CONTROL)
        .role(Role::ListBoxOption)
        .on(chosen.unwrap_or(lit))
        .held(PRESSED)
        .pointed(Do::Core(DeskIntent::Picker(PickerAct::Point(on))))
        .press(pick);
    let row = if lit { row.fill(HOVER) } else { row };
    let row = if can { row } else { row.fade(UNUSABLE) };
    column([row]).pads([0.0, 0.0, 2.0, 0.0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::told::told;

    #[test]
    fn the_chip_over_the_settings_says_what_they_are() {
        let controls = ControlsSummary {
            model: Some("Opus 4.5".to_owned()),
            effort: Some("high".to_owned()),
            permission: None,
            mode: None,
        };
        let open = Do::Open("the picker".to_owned());
        let said =
            told(move || runs_on("claude", &controls, None, Offer::Ready(open.clone()), None));
        let name = format!("\"{}: Opus 4.5 · High\"", said::WHAT);
        assert!(said.contains(&name), "{said}");
    }
}
